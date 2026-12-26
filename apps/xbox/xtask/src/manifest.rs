//! The package's manifest and pictures: `package/AppxManifest.xml` as the repository has it, what
//! differs in the packages made from it, and what must hold for all.

use std::fs;
use std::path::Path;

use xtask::Result;
use xtask::workspace::Workspace;

use crate::xml::{escape, tags};

/// What the app asks for. `hevcPlayback` is restricted: the Store wants to be told what for
/// (docs/XBOX.md), and would for another.
const CAPABILITIES: &[&str] = &["internetClient", "privateNetworkClientServer", "removableStorage", "hevcPlayback"];

/// The types of file it opens, which are all that `removableStorage` shows it of a USB drive: the
/// videos and subtitles of the drive's page (`pley-uwp` tests that they are the page's).
const FILE_TYPES: &[&str] =
    &[".mkv", ".webm", ".mp4", ".m4v", ".mov", ".ts", ".m2ts", ".mts", ".avi", ".mpg", ".mpeg", ".srt", ".vtt"];

/// The pictures the manifest names, with their size at 100 %.
const PICTURES: &[(&str, u32, u32)] = &[
    ("StoreLogo", 50, 50),
    ("Square44x44Logo", 44, 44),
    ("Square71x71Logo", 71, 71),
    ("Square150x150Logo", 150, 150),
    ("Square310x310Logo", 310, 310),
    ("Wide310x150Logo", 310, 150),
    ("SplashScreen", 620, 300),
];
/// The scales each is drawn at, in percent. A console draws at 200.
const SCALES: &[u32] = &[100, 125, 150, 200, 400];
/// The small icon's sizes in lists and in a computer's taskbar, on its tile and without.
const TARGET_SIZES: &[u32] = &[16, 24, 32, 48, 256];

/// The manifest's text.
#[derive(Clone)]
pub struct Manifest(pub String);

/// The identity Partner Center gave the app, which the Store's package must have.
pub struct Store {
    name: String,
    publisher: String,
    publisher_name: String,
}

impl Store {
    /// `package/store.json`, or `None` until the app has a name in the Store.
    pub fn read(ws: &Workspace) -> Result<Option<Store>> {
        let path = ws.root.join("package/store.json");
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Store::parse(&text).map_err(|e| format!("{}: {e}", path.display()).into())
    }

    fn parse(text: &str) -> Result<Option<Store>> {
        let json: serde_json::Value = serde_json::from_str(text)?;
        let value = |key: &str| json[key].as_str().map(str::to_owned).ok_or(format!("no \"{key}\""));
        let store = Store {
            name: value("name")?,
            publisher: value("publisher")?,
            publisher_name: value("publisherDisplayName")?,
        };
        match [&store.name, &store.publisher, &store.publisher_name].iter().filter(|v| v.is_empty()).count() {
            0 => Ok(Some(store)),
            3 => Ok(None),
            _ => Err("name, publisher and publisherDisplayName go together".into()),
        }
    }
}

impl Manifest {
    /// The repository's: the package a console in Developer Mode installs.
    pub fn read(ws: &Workspace) -> Result<Manifest> {
        let path = ws.root.join("package/AppxManifest.xml");
        Ok(Manifest(fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?))
    }

    /// The same for a computer, which installs no package for an Xbox alone.
    pub fn for_computer(&self) -> Result<Manifest> {
        self.with("TargetDeviceFamily", "Name", "Windows.Universal")
    }

    /// The same as the Store takes it.
    pub fn for_store(&self, store: &Store) -> Result<Manifest> {
        let shown = "<PublisherDisplayName>Pley</PublisherDisplayName>";
        if !self.0.contains(shown) {
            return Err("AppxManifest.xml: no publisher to replace".into());
        }
        let named = format!("<PublisherDisplayName>{}</PublisherDisplayName>", escape(&store.publisher_name));
        Manifest(self.0.replace(shown, &named)).with("Identity", "Name", &store.name)?.with(
            "Identity",
            "Publisher",
            &store.publisher,
        )
    }

    /// The manifest with another value for an element's attribute.
    fn with(&self, element: &str, attribute: &str, value: &str) -> Result<Manifest> {
        let at = tags(&self.0).iter().find(|t| t.name == element).and_then(|t| t.at(attribute));
        let at = at.ok_or_else(|| format!("AppxManifest.xml: no {element} with a {attribute}"))?;
        Ok(Manifest(format!("{}{}{}", &self.0[..at.start], escape(value), &self.0[at.end..])))
    }

    /// An element's attribute, of the first element that has it.
    pub fn get(&self, element: &str, attribute: &str) -> Option<&str> {
        self.all(element, attribute).first().copied()
    }

    /// The attribute of every such element.
    fn all(&self, element: &str, attribute: &str) -> Vec<&str> {
        tags(&self.0).iter().filter(|t| t.name == element).filter_map(|t| t.get(attribute)).collect()
    }

    /// The types of file the app opens, as `.mkv`.
    fn file_types(&self) -> Vec<&str> {
        self.0.split("<uap:FileType>").skip(1).filter_map(|rest| rest.split('<').next()).collect()
    }

    /// The version, as `1.2.3.0`.
    pub fn version(&self) -> &str {
        self.get("Identity", "Version").unwrap_or_default()
    }

    /// Whether the Store takes the version: it starts at 1.
    pub fn is_storable(&self) -> bool {
        self.version().split('.').next().and_then(|n| n.parse().ok()).is_some_and(|n: u16| n > 0)
    }

    /// What is wrong with the repository's manifest, for an app of this version that speaks these
    /// languages.
    pub fn problems(&self, binary: &str, version: &str, languages: &[String]) -> Vec<String> {
        let mut wrong = Vec::new();
        let mut expect = |what: &str, found: Option<&str>, wanted: &str| {
            if found != Some(wanted) {
                wrong.push(format!("the manifest's {what} is {}, not {wanted}", found.unwrap_or("missing")));
            }
        };
        expect("version", self.get("Identity", "Version"), &format!("{version}.0"));
        expect("processor", self.get("Identity", "ProcessorArchitecture"), "x64");
        expect("device family", self.get("TargetDeviceFamily", "Name"), "Windows.Xbox");
        expect("program", self.get("Application", "Executable"), &format!("{binary}.exe"));

        let mut named = self.all("Resource", "Language");
        named.sort_unstable();
        if named != languages {
            wrong.push(format!("the manifest names {}, and the app speaks {}", named.join(" "), languages.join(" ")));
        }
        let asked = tags(&self.0);
        let asked = asked.iter().filter(|t| t.name.ends_with("Capability")).filter_map(|t| t.get("Name"));
        for capability in asked.clone().filter(|c| !CAPABILITIES.contains(c)) {
            wrong.push(format!("the manifest asks for {capability}, which the app doesn't use"));
        }
        for capability in CAPABILITIES.iter().filter(|c| !asked.clone().any(|a| a == **c)) {
            wrong.push(format!("the manifest doesn't ask for {capability}, which the app uses"));
        }
        let types = self.file_types();
        if types != FILE_TYPES {
            wrong.push(format!("the manifest opens {}, and the app {}", types.join(" "), FILE_TYPES.join(" ")));
        }
        for (picture, ..) in PICTURES {
            if !self.0.contains(&format!("pictures\\{picture}.png")) {
                wrong.push(format!("the manifest has no {picture}.png"));
            }
        }
        wrong
    }
}

/// The languages the app has words in, sorted: the shared catalogs' folders.
pub fn languages(ws: &Workspace) -> Result<Vec<String>> {
    let folder = ws.repo.join("apps/webos/crates/i18n/locales");
    let mut found = Vec::new();
    for entry in fs::read_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))? {
        let entry = entry?;
        if entry.path().is_dir() {
            found.push(entry.file_name().into_string().map_err(|_| "a language that isn't UTF-8")?);
        }
    }
    found.sort_unstable();
    Ok(found)
}

/// What is wrong with the pictures in `folder`: one missing, of another size, or that nothing names.
pub fn picture_problems(folder: &Path) -> Result<Vec<String>> {
    let mut wanted = Vec::new();
    for (picture, width, height) in PICTURES {
        for scale in SCALES {
            // Halves round up, as `scripts/render-icons.mjs` draws them.
            let [width, height] = [width, height].map(|side| (side * scale + 50) / 100);
            wanted.push((format!("{picture}.scale-{scale}.png"), width, height));
        }
    }
    for size in TARGET_SIZES {
        for form in ["", "_altform-unplated"] {
            wanted.push((format!("Square44x44Logo.targetsize-{size}{form}.png"), *size, *size));
        }
    }
    let mut wrong = Vec::new();
    for (picture, width, height) in &wanted {
        match fs::read(folder.join(picture)).ok().as_deref().and_then(png_size) {
            None => wrong.push(format!("no picture {picture}: draw them with `bun scripts/render-icons.mjs`")),
            Some(size) if size == (*width, *height) => {}
            Some((w, h)) => wrong.push(format!("{picture} is {w} by {h}, not {width} by {height}")),
        }
    }
    for entry in fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if !wanted.iter().any(|(picture, ..)| *picture == name) {
            wrong.push(format!("nothing shows the picture {name}"));
        }
    }
    Ok(wrong)
}

/// A PNG's width and height.
fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    let side = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
    data.starts_with(b"\x89PNG\r\n\x1a\n").then_some(())?;
    Some((side(16)?, side(20)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{XBOX, locate};

    /// The version of the app's own package.
    fn app_version(ws: &Workspace) -> String {
        let manifest = fs::read_to_string(ws.root.join("crates/app/Cargo.toml")).unwrap();
        let version = manifest.lines().find_map(|l| l.strip_prefix("version = \"")).unwrap();
        version.trim_end_matches('"').to_owned()
    }

    #[test]
    fn the_manifest_has_the_apps_version_languages_and_pictures() {
        let ws = locate();
        let manifest = Manifest::read(&ws).unwrap();
        let languages = languages(&ws).unwrap();
        assert!(languages.len() >= 10, "{languages:?}");
        let wrong = manifest.problems(XBOX.binary, &app_version(&ws), &languages);
        assert!(wrong.is_empty(), "{wrong:?}");
        let wrong = picture_problems(&ws.root.join("package/pictures")).unwrap();
        assert!(wrong.is_empty(), "{wrong:?}");
        assert_eq!(manifest.get("Resource", "Language"), Some("en"), "the first stands in for the others");
    }

    #[test]
    fn a_manifest_that_disagrees_is_refused() {
        let manifest = Manifest::read(&locate()).unwrap().for_computer().unwrap();
        let asks = "<Capability Name=\"internetClient\"/>";
        let more = format!("{asks}<rescap:Capability Name=\"runFullTrust\"/>");
        let manifest = manifest.0.replace(asks, &more).replace("removableStorage", "videosLibrary");
        let manifest = Manifest(manifest.replace(".webm", ".wmv"));
        let wrong = manifest.problems("other", "9.9.9", &["en".to_owned()]);
        let parts = ["version is", "9.9.9.0", "Windows.Xbox", "other.exe", "speaks en", "for runFullTrust"];
        for part in parts.into_iter().chain(["for videosLibrary", "for removableStorage", "opens .mkv .wmv"]) {
            assert!(wrong.iter().any(|w| w.contains(part)), "{part}: {wrong:?}");
        }
    }

    #[test]
    fn the_stores_package_has_the_stores_identity() {
        let manifest = Manifest::read(&locate()).unwrap();
        let store = r#"{"name": "1234.Pley", "publisher": "CN=AB-12", "publisherDisplayName": "A & B"}"#;
        let store = manifest.for_store(&Store::parse(store).unwrap().unwrap()).unwrap();
        assert_eq!(store.get("Identity", "Name"), Some("1234.Pley"));
        assert_eq!(store.get("Identity", "Publisher"), Some("CN=AB-12"));
        assert!(store.0.contains("<PublisherDisplayName>A &amp; B</PublisherDisplayName>"));
        assert_eq!(store.version(), manifest.version());

        let none = r#"{"name": "", "publisher": "", "publisherDisplayName": ""}"#;
        assert!(Store::parse(none).unwrap().is_none());
        assert!(Store::parse(r#"{"name": "x", "publisher": "", "publisherDisplayName": ""}"#).is_err());
        assert!(Store::read(&locate()).is_ok());
    }

    #[test]
    fn the_store_takes_versions_from_1() {
        let of = |version: &str| Manifest(format!("<Identity Version=\"{version}\"/>")).is_storable();
        assert!(of("1.0.0.0") && of("12.3.4.0"));
        assert!(!of("0.9.0.0") && !of(""));
    }
}
