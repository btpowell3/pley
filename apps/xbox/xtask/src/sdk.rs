//! The Windows SDK's tools, and PowerShell.

use std::path::{Path, PathBuf};
use std::process::Command;

use xtask::Result;

/// One of the SDK's programs for x64, such as `makeappx`, from the newest SDK that has it.
pub fn tool(name: &str) -> Result<Command> {
    let programs = std::env::var_os("ProgramFiles(x86)").unwrap_or_else(|| "C:\\Program Files (x86)".into());
    let bin = Path::new(&programs).join("Windows Kits/10/bin");
    let found = newest(&bin, &format!("{name}.exe"));
    found.map(Command::new).ok_or_else(|| format!("no {name}: install the Windows SDK").into())
}

/// `<bin>/<version>/x64/<file>` of the highest version that has the file.
fn newest(bin: &Path, file: &str) -> Option<PathBuf> {
    let folders = std::fs::read_dir(bin).ok()?.flatten();
    let versions = folders.filter_map(|folder| {
        let name = folder.file_name().into_string().ok()?;
        let version: Vec<u32> = name.split('.').map(str::parse).collect::<Result<_, _>>().ok()?;
        let path = folder.path().join("x64").join(file);
        path.is_file().then_some((version, path))
    });
    versions.max().map(|(_, path)| path)
}

/// Runs a command that says little of use when it works, and shows what it said when it doesn't. The
/// command itself is never shown: it may hold a password.
pub fn quietly(mut command: Command) -> Result<()> {
    let program = Path::new(command.get_program()).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let output = command.output().map_err(|e| format!("{program}: {e}"))?;
    if !output.status.success() {
        let said = [output.stdout, output.stderr].map(|said| String::from_utf8_lossy(&said).trim().to_owned());
        return Err(format!("{program} failed ({}):\n{}", output.status, said.join("\n")).into());
    }
    Ok(())
}

/// Windows PowerShell, which every Windows has.
pub fn powershell() -> Command {
    let mut command = Command::new("powershell.exe");
    command.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass"]);
    // PowerShell 7's own modules, which this one can't load, when that is what runs cargo.
    command.env_remove("PSModulePath");
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_version_is_by_number() {
        let bin = std::env::temp_dir().join(format!("pley-xbox-sdk-{}", std::process::id()));
        for (version, has) in [("10.0.9.0", true), ("10.0.10.0", true), ("10.0.11.0", false), ("x64", false)] {
            let folder = bin.join(version).join("x64");
            std::fs::create_dir_all(&folder).unwrap();
            if has {
                std::fs::write(folder.join("t.exe"), "").unwrap();
            }
        }
        assert_eq!(newest(&bin, "t.exe"), Some(bin.join("10.0.10.0").join("x64").join("t.exe")));
        assert_eq!(newest(&bin, "u.exe"), None);
        std::fs::remove_dir_all(&bin).unwrap();
    }
}
