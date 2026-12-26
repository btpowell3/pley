//! Pley for Xbox's build tasks, run from `apps/xbox` as `cargo xtask <task>` (an alias in
//! `.cargo/config.toml`):
//!
//! - `build`: the app's release binary, with this machine's folders replaced in the paths it records;
//! - `package`: the bundle a console in Developer Mode installs, and the upload for the Store;
//! - `install`, `uninstall`: the app on this computer, without a package;
//! - `check`: the licenses of what the binary is built from, the manifest and its pictures, and the
//!   binary, as the Store looks at it;
//! - `licenses`: NOTICES.txt, the licenses of what the binary and the package carry;
//! - `apis`: the functions the Store lets an app call, for the machines without its kit.
//!
//! They share the licenses and the workspace with Pley for LG TV's (`apps/webos/xtask`), and run on
//! Windows with its SDK.

mod apis;
mod manifest;
mod package;
mod pe;
mod sdk;
mod xml;
mod zip;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use xtask::Result;
use xtask::args::{Args, run_command};
use xtask::folders::{leak_markers, private_folders};
use xtask::licenses;
use xtask::workspace::{App, Graph, Metadata, Workspace};

use apis::Apis;
use manifest::{Manifest, Store};
use package::Signature;

/// The app as the console has it.
const XBOX: App = App {
    name: "Pley for Xbox",
    package: "pley-xbox",
    binary: "pley-xbox",
    target: "x86_64-pc-windows-msvc",
    features: None,
};

/// The fake server's videos, in the repository.
const SAMPLES: &str = "apps/android/testing/fixtures/src/main/resources/app/pley/android/fixtures/media";

const USAGE: &str = "\
usage: cargo xtask <task>

  build [--debug] [--locked]
      The app's release binary with its symbols beside it, paths remapped. --debug makes the one
      that has the fake server and takes arguments.
  package [--no-build] [--locked] [--certificate <file.pfx>] [--out <folder>]
      Builds (unless --no-build) and packs out/pley-xbox-<version>.msixbundle, for a console in
      Developer Mode. Signed with the certificate, whose password is in XBOX_CERTIFICATE_PASSWORD,
      else with one made for it. With the Store's identity in package/store.json, also
      out/pley-xbox-<version>.msixupload.
  install [--debug] [--no-build] [--locked] [-- <argument>...]
      The app on this computer, from out/computer. A --debug one starts with the arguments.
  uninstall
      Takes it off again, with its data.
  check [--binary <file>] [--licenses-only]
      The licenses of the crates the binary is built from, then the manifest, its pictures and the
      binary (by default the one `build` makes).
  licenses [--out <file>]
      NOTICES.txt (by default out/NOTICES.txt).
  apis
      Writes xtask/apis.txt for the binary `build` makes, from the Windows App Certification Kit.
";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h" || a == "help") {
        print!("{USAGE}");
        return if args.is_empty() { ExitCode::FAILURE } else { ExitCode::SUCCESS };
    }
    let task = args.remove(0);
    match run(&task, Args(args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(task: &str, mut args: Args) -> Result<()> {
    let ws = locate();
    match task {
        "build" => {
            let (debug, locked) = (args.flag("--debug"), args.flag("--locked"));
            args.done()?;
            println!("{}", build(&ws, debug, locked)?.display());
            Ok(())
        }
        "package" => {
            let (built, locked) = (args.flag("--no-build"), args.flag("--locked"));
            let signature = args.value("--certificate")?.map_or(Signature::Made, |file| Signature::Given(file.into()));
            let out = args.value("--out")?.map_or_else(|| ws.out_dir(), PathBuf::from);
            args.done()?;
            if !built {
                build(&ws, false, locked)?;
            }
            make_packages(&ws, &signature, &out)
        }
        "install" => {
            let split = args.0.iter().position(|a| a == "--").unwrap_or(args.0.len());
            let arguments: Vec<String> = args.0.split_off(split).into_iter().skip(1).collect();
            let (debug, built, locked) = (args.flag("--debug"), args.flag("--no-build"), args.flag("--locked"));
            args.done()?;
            if !debug && !arguments.is_empty() {
                return Err("only a --debug build takes arguments".into());
            }
            if !built {
                build(&ws, debug, locked)?;
            }
            install(&ws, debug, &arguments)
        }
        "uninstall" => {
            args.done()?;
            uninstall(&ws)
        }
        "check" => {
            let binary = args.value("--binary")?.map(PathBuf::from);
            let licenses_only = args.flag("--licenses-only");
            args.done()?;
            check(&ws, binary, licenses_only)
        }
        "licenses" => {
            let out = args.value("--out")?.map_or_else(|| ws.out_dir().join("NOTICES.txt"), PathBuf::from);
            args.done()?;
            if let Some(folder) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(folder)?;
            }
            fs::write(&out, notices(&ws, &ws.metadata(Some(XBOX.target))?)?)?;
            println!("{}", out.display());
            Ok(())
        }
        "apis" => {
            args.done()?;
            let binary = read_binary(&default_binary(&ws.metadata(None)?.target_directory, false))?;
            let kit = Apis::kits()?.ok_or_else(|| format!("no {}", apis::kit_folder().display()))?;
            Ok(fs::write(ws.root.join("xtask/apis.txt"), kit.text(&pe::imports(&binary)?))?)
        }
        _ => Err(format!("no task \"{task}\"\n\n{USAGE}").into()),
    }
}

/// `apps/xbox`, the workspace this xtask was built in.
fn locate() -> Workspace {
    Workspace::of(XBOX, env!("CARGO_MANIFEST_DIR"))
}

/// The binary `build` makes.
fn default_binary(target_dir: &Path, debug: bool) -> PathBuf {
    let profile = if debug { "debug" } else { "release" };
    target_dir.join(XBOX.target).join(profile).join(XBOX.binary).with_extension("exe")
}

fn read_binary(path: &Path) -> Result<Vec<u8>> {
    Ok(fs::read(path).map_err(|e| format!("{}: {e} (make it with `cargo xtask build`)", path.display()))?)
}

/// `cargo xtask build`: the binary's path.
fn build(ws: &Workspace, debug: bool, locked: bool) -> Result<PathBuf> {
    // Either variable replaces the flags in .cargo/config.toml instead of adding to them, and the app
    // would need a C++ runtime that no console has.
    for var in ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"] {
        if std::env::var_os(var).is_some_and(|v| !v.is_empty()) {
            return Err(
                format!("{var} is set, which would replace the app's flags in .cargo/config.toml: unset it").into()
            );
        }
    }
    let target_dir = ws.metadata(None)?.target_directory;
    let mut command = ws.cargo();
    command.args(["build", "--target", XBOX.target, "--package", XBOX.package, "--bin", XBOX.binary]);
    if locked {
        command.arg("--locked");
    }
    if debug {
        command.args(["--features", "fixtures"]);
    } else {
        let folders = private_folders(ws, &target_dir);
        let remaps: Vec<String> =
            folders.iter().map(|(from, to)| format!("--remap-path-prefix={}={to}", from.display())).collect();
        command.arg("--release");
        // Arrays given with --config add to the config file's: these come after its flags.
        command.arg("--config").arg(format!("target.{}.rustflags={}", XBOX.target, serde_json::to_string(&remaps)?));
        // The names of its functions, in the .pdb beside it, which the Store reads crashes with.
        command.args(["--config", "profile.release.strip=false"]);
    }
    run_command(command)?;
    Ok(default_binary(&target_dir, debug))
}

/// `cargo xtask package`.
fn make_packages(ws: &Workspace, signature: &Signature, out: &Path) -> Result<()> {
    let meta = ws.metadata(Some(XBOX.target))?;
    let manifest = Manifest::read(ws)?;
    let version = &meta.package(XBOX.package)?.version;
    fail_on("package", manifest.problems(XBOX.binary, version, &manifest::languages(ws)?))?;
    let binary = default_binary(&meta.target_directory, false);
    let notices = notices(ws, &meta)?;
    let name = format!("{}-{version}", XBOX.package);
    fs::create_dir_all(out)?;

    let folder = ws.out_dir().join("console");
    package::lay_out(ws, &binary, &manifest, &notices, &folder)?;
    let path = out.join(format!("{name}.msixbundle"));
    package::bundle(ws, &folder, &manifest, Some(signature), &path)?;
    println!("{} ({} bytes)", path.display(), fs::metadata(&path)?.len());

    match Store::read(ws)? {
        None => println!("no upload for the Store: package/store.json has no identity"),
        Some(_) if !manifest.is_storable() => {
            println!("no upload for the Store: it takes versions from 1.0.0, not {version}")
        }
        Some(store) => {
            let folder = ws.out_dir().join("store");
            let manifest = manifest.for_store(&store)?;
            package::lay_out(ws, &binary, &manifest, &notices, &folder)?;
            let bundle = folder.join("..").join(format!("{name}-store.msixbundle"));
            package::bundle(ws, &folder, &manifest, None, &bundle)?;
            let path = out.join(format!("{name}.msixupload"));
            package::upload(&bundle, &binary.with_file_name("pley_xbox.pdb"), &path)?;
            fs::remove_file(&bundle)?;
            println!("{} ({} bytes)", path.display(), fs::metadata(&path)?.len());
        }
    }
    Ok(())
}

/// `cargo xtask install`.
fn install(ws: &Workspace, debug: bool, arguments: &[String]) -> Result<()> {
    let meta = ws.metadata(Some(XBOX.target))?;
    let folder = ws.out_dir().join("computer");
    // An app that runs holds its files.
    uninstall_keeping_data(ws)?;
    let manifest = Manifest::read(ws)?.for_computer()?;
    package::lay_out(ws, &default_binary(&meta.target_directory, debug), &manifest, &notices(ws, &meta)?, &folder)?;
    if debug {
        // Windows starts apps without a command line, so a debug build reads this.
        fs::write(folder.join("args.txt"), arguments.join("\n"))?;
        // An app container reads none of the repository, where the fake server's videos are.
        package::copy_folder(&ws.repo.join(SAMPLES), &folder.join("media"))?;
    }
    let mut register = sdk::powershell();
    register.args(["-Command", "Add-AppxPackage -Register $env:PLEY_MANIFEST -ForceUpdateFromAnyVersion"]);
    register.env("PLEY_MANIFEST", folder.join("AppxManifest.xml"));
    sdk::quietly(register)
        .map_err(|e| format!("{e}\nWindows installs it once Developer Mode is on, in its settings for developers"))?;
    println!("Pley is in the Start menu, from {}", folder.display());
    Ok(())
}

/// Takes the registered app off, if there is one, so that its folder can be written again.
fn uninstall_keeping_data(ws: &Workspace) -> Result<()> {
    remove(ws, "-PreserveApplicationData")
}

/// `cargo xtask uninstall`.
fn uninstall(ws: &Workspace) -> Result<()> {
    remove(ws, "")
}

fn remove(ws: &Workspace, option: &str) -> Result<()> {
    let manifest = Manifest::read(ws)?;
    let mut remove = sdk::powershell();
    remove.arg("-Command").arg(format!("Get-AppxPackage -Name $env:PLEY_NAME | Remove-AppxPackage {option}"));
    remove.env("PLEY_NAME", manifest.get("Identity", "Name").ok_or("a manifest without a name")?);
    sdk::quietly(remove)
}

/// `cargo xtask check`.
fn check(ws: &Workspace, binary: Option<PathBuf>, licenses_only: bool) -> Result<()> {
    let meta = ws.metadata(Some(XBOX.target))?;
    let deny = ws.repo.join("deny.toml");
    let allowed =
        licenses::allowed_licenses(&fs::read_to_string(&deny).map_err(|e| format!("{}: {e}", deny.display()))?)?;
    // Build scripts and procedural macros too, as in scripts/check-licenses.ps1 and cargo-deny.
    let graph = meta.select(&ws.tree(XBOX.target, Graph::Build)?)?;
    let mut wrong = licenses::problems(&graph, &allowed);
    println!("{}: {} crates, licenses checked against deny.toml", XBOX.package, graph.len());

    if !licenses_only {
        let manifest = Manifest::read(ws)?;
        let languages = manifest::languages(ws)?;
        wrong.extend(manifest.problems(XBOX.binary, &meta.package(XBOX.package)?.version, &languages));
        wrong.extend(manifest::picture_problems(&ws.root.join("package/pictures"))?);
        println!("the manifest: version {}, {} languages", manifest.version(), languages.len());

        let path = binary.unwrap_or_else(|| default_binary(&meta.target_directory, false));
        let data = read_binary(&path)?;
        let (kept, kit) = (Apis::kept(), Apis::kits()?);
        let imports = pe::imports(&data)?;
        println!(
            "{}: {} bytes (budget {}), calls {} functions of Windows, checked against {}",
            path.display(),
            data.len(),
            pe::SIZE_BUDGET,
            imports.values().map(|f| f.len()).sum::<usize>(),
            if kit.is_some() { "the certification kit's list" } else { "apis.txt" }
        );
        let private = leak_markers(ws, &meta.target_directory);
        wrong.extend(pe::check(&data, kit.as_ref().unwrap_or(&kept), &private, pe::SIZE_BUDGET)?);
        if let Some(kit) = &kit {
            let new = imports.keys().filter(|library| kit.knows(library) && !kept.knows(library));
            wrong.extend(new.map(|library| format!("apis.txt has no {library}: run `cargo xtask apis`")));
        }
    }
    fail_on("check", wrong)?;
    println!("check passed");
    Ok(())
}

/// Says what is wrong, and fails if anything is.
fn fail_on(task: &str, wrong: Vec<String>) -> Result<()> {
    for problem in &wrong {
        eprintln!("  {problem}");
    }
    match wrong.len() {
        0 => Ok(()),
        1 => Err(format!("{task} failed: 1 problem").into()),
        n => Err(format!("{task} failed: {n} problems").into()),
    }
}

/// NOTICES.txt for the crates compiled into the binary and the shared assets.
fn notices(ws: &Workspace, meta: &Metadata) -> Result<String> {
    let release = meta.select(&ws.tree(XBOX.target, Graph::Release)?)?;
    let (text, without) = licenses::notices(&release, XBOX.name, &ws.repo.join("apps/webos"))?;
    if !without.is_empty() {
        eprintln!(
            "note: these packages carry no license text, so NOTICES.txt names their license: {}",
            without.join(", ")
        );
    }
    Ok(text)
}
