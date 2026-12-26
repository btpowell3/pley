//! Which functions of Windows an app from the Store may call. The Windows App Certification Kit,
//! part of the Windows SDK, has the list the Store holds apps to. `apis.txt` keeps its lines for the
//! libraries Pley calls, for the machines without the kit.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use xtask::Result;

use crate::pe::Imports;
use crate::xml;

const KEPT: &str = include_str!("../apis.txt");

const HEAD: &str = "\
# The functions an app from the Microsoft Store may call, of the libraries Pley for Xbox calls: from
# the Windows App Certification Kit's SupportedAPIs-x64.xml, by `cargo xtask apis`.
";

/// Functions the SDK's own WindowsApp.lib takes by number, for which the kit's list has only the name.
const BY_NUMBER: &[(&str, &str, &str)] =
    &[("oleaut32.dll", "#200", "GetErrorInfo"), ("oleaut32.dll", "#201", "SetErrorInfo")];

/// The functions an app may call, by their library.
pub struct Apis {
    libraries: BTreeMap<String, BTreeSet<String>>,
    /// Whether this is the kit's whole list, rather than what the repository keeps of it.
    whole: bool,
}

impl Apis {
    /// The list kept in the repository.
    pub fn kept() -> Apis {
        Apis::parse(KEPT)
    }

    /// The kit's, on a machine that has it.
    pub fn kits() -> Result<Option<Apis>> {
        let file = kit_folder().join("SupportedAPIs-x64.xml");
        if !file.is_file() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let mut libraries = BTreeMap::<String, BTreeSet<String>>::new();
        for api in xml::tags(&text).iter().filter(|t| t.name == "API") {
            let (Some(name), Some(library)) = (api.get("Name"), api.get("ModuleName")) else { continue };
            let functions = libraries.entry(library.to_ascii_lowercase()).or_default();
            functions.insert(name.to_owned());
            if let Some(number) = api.get("Ordinal") {
                functions.insert(format!("#{number}"));
            }
        }
        Ok(Some(Apis { libraries, whole: true }))
    }

    /// Reads `library: function function …` lines.
    pub fn parse(text: &str) -> Apis {
        let lines = text.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once(':'));
        let libraries = lines
            .map(|(library, functions)| {
                (library.to_owned(), functions.split_whitespace().map(str::to_owned).collect::<BTreeSet<_>>())
            })
            .collect();
        Apis { libraries, whole: false }
    }

    /// Whether an app may call the library's function.
    pub fn has(&self, library: &str, function: &str) -> bool {
        let by_number = BY_NUMBER.iter().find(|(l, number, _)| *l == library && *number == function);
        let function = by_number.map_or(function, |(_, _, name)| name);
        self.libraries.get(library).is_some_and(|functions| functions.contains(function))
    }

    /// Whether the list has the library.
    pub fn knows(&self, library: &str) -> bool {
        self.libraries.contains_key(library)
    }

    /// Why a function of the library isn't one an app may call.
    pub fn refusal(&self, library: &str) -> &'static str {
        if self.whole || self.knows(library) {
            "the Store lets no app call"
        } else {
            "isn't in apis.txt: `cargo xtask apis` adds the library if the Store lets apps call it"
        }
    }

    /// `apis.txt`, for a binary with these imports.
    pub fn text(&self, imports: &Imports) -> String {
        let mut text = HEAD.to_owned();
        for (library, functions) in &self.libraries {
            if imports.contains_key(library) {
                let functions: Vec<&str> = functions.iter().map(String::as_str).collect();
                text.push_str(&format!("{library}: {}\n", functions.join(" ")));
            }
        }
        text
    }
}

/// Where the SDK's installer puts the kit.
pub fn kit_folder() -> PathBuf {
    let programs = std::env::var_os("ProgramFiles(x86)").unwrap_or_else(|| "C:\\Program Files (x86)".into());
    Path::new(&programs).join("Windows Kits/10/App Certification Kit")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_function_is_looked_up_in_its_library() {
        let apis = Apis::parse("# a comment: with a colon\nkernel32.dll: CreateFileW #7\noleaut32.dll: GetErrorInfo\n");
        assert!(apis.has("kernel32.dll", "CreateFileW") && apis.has("kernel32.dll", "#7"));
        assert!(!apis.has("ntdll.dll", "CreateFileW") && !apis.has("kernel32.dll", "NtOpenFile"));
        assert!(apis.has("oleaut32.dll", "#200"), "taken by its number");
        assert!(!apis.has("oleaut32.dll", "#201"));
    }

    #[test]
    fn the_kept_list_and_the_kits_say_what_apps_may_call() {
        // An SDK's kit has the functions of its own version of Windows: only what is in all of them is
        // looked for.
        for apis in [Some(Apis::kept()), Apis::kits().unwrap()].into_iter().flatten() {
            assert!(apis.has("kernel32.dll", "CreateFileW"));
            assert!(!apis.has("kernel32.dll", "CreateProcessAsUserW"));
        }
    }
}
