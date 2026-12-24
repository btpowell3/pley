//! The folders of the machine that builds, which no app may name.

use std::path::{Path, PathBuf};

use crate::workspace::Workspace;

/// The folders of this machine that paths compiled into the binary can start with, each with
/// the name it gets instead, broadest first (rustc applies the last prefix that matches): the
/// home folder, rustup's and cargo's (third-party sources), the repository and cargo's target
/// folder (generated sources). The binary then names no user and builds the same anywhere.
pub fn private_folders(ws: &Workspace, target_dir: &Path) -> Vec<(PathBuf, &'static str)> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = var("HOME").or_else(|| var("USERPROFILE"));
    let rustup = var("RUSTUP_HOME").or_else(|| home.as_ref().map(|h| h.join(".rustup")));
    let cargo = var("CARGO_HOME").or_else(|| home.as_ref().map(|h| h.join(".cargo")));
    [
        (home, "/home"),
        (rustup, "/rustup"),
        (cargo, "/cargo"),
        (Some(ws.repo.clone()), "/pley"),
        (Some(target_dir.to_owned()), "/target"),
    ]
    .into_iter()
    .filter_map(|(from, to)| from.map(|from| (from, to)))
    .collect()
}

/// What a path that escaped the remapping looks like in the binary: each private folder with a
/// separator after it. A folder that is its own new name, or too short to tell from other text,
/// is left out.
pub fn leak_markers(ws: &Workspace, target_dir: &Path) -> Vec<String> {
    private_folders(ws, target_dir)
        .into_iter()
        .map(|(from, to)| (from.display().to_string(), to))
        .filter(|(from, to)| from.len() >= 5 && from != to)
        .map(|(from, _)| format!("{}{}", from.trim_end_matches(['/', '\\']), std::path::MAIN_SEPARATOR))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remaps_the_broadest_folder_first() {
        let ws = Workspace::own();
        let folders = private_folders(&ws, Path::new("/somewhere/target"));
        let names: Vec<&str> = folders.iter().map(|(_, to)| *to).collect();
        assert_eq!(&names[names.len() - 2..], ["/pley", "/target"]);
        assert!(ws.repo.join("deny.toml").is_file(), "{}", ws.repo.display());

        let markers = leak_markers(&ws, Path::new("/target"));
        let sep = std::path::MAIN_SEPARATOR;
        assert!(markers.contains(&format!("{}{sep}", ws.repo.display())), "{markers:?}");
        assert!(!markers.iter().any(|m| m.starts_with("/target")), "a folder that is its own new name: {markers:?}");
    }
}
