//! Mixed video folders. Classify from the walk alone, before comparing
//! with previous scans. An unchanged video can gain or lose a tvshow.nfo.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::parse::{episode_prefix, film_like_season, season_from_dir, show_dir, title_and_year};
use super::walk::{Walked, is_strm};
use super::{FolderKind, LibraryKind};
use crate::util::normalize_key;

/// The root to give the episode parser, or None for a movie. A show
/// under a grouping folder is named after the show, not the group.
pub(super) fn episode_root<'a>(path: &'a Path, root: &'a Path, shows: &HashSet<PathBuf>) -> Option<&'a Path> {
    let parent = path.parent()?;
    let stem = path.file_stem()?.to_str()?;
    let numbered = episode_prefix(stem);
    for dir in parent.ancestors().take_while(|dir| *dir != root) {
        if shows.contains(dir) {
            return dir.parent();
        }
        let name = dir.file_name()?.to_str()?;
        if season_from_dir(name).is_some() {
            let show = dir.parent()?;
            // The folder may be a film's (`S21 The Khmer Rouge`): with no
            // show above it, or a name like a film's, the file's name has to
            // say it is an episode.
            if show == root {
                if numbered.is_some() {
                    return Some(root);
                }
            } else if numbered.is_some() || !film_like_season(name, stem) {
                return show.parent();
            }
        }
    }

    let prefix = numbered?;
    if parent == root {
        return Some(root);
    }
    // Loose files in the same folder may be episodes of different shows.
    // Keep a matching show's folder for its artwork, year and provider ids.
    let (folder, _) = title_and_year(parent.file_name()?.to_str()?);
    if prefix.is_empty() || normalize_key(&prefix) == normalize_key(&folder) { parent.parent() } else { Some(parent) }
}

/// The folders whose `tvshow.nfo` says they are a show's, of the NFO files
/// a walk listed.
pub(super) fn show_folders<'a>(nfo_files: impl Iterator<Item = &'a PathBuf>) -> HashSet<PathBuf> {
    nfo_files
        .filter(|p| p.file_name().is_some_and(|s| s.eq_ignore_ascii_case("tvshow.nfo")))
        .filter_map(|p| p.parent())
        .map(Path::to_path_buf)
        .collect()
}

pub(super) fn classify(walk: &mut Walked, folders: &HashMap<PathBuf, FolderKind>, read_nfo: bool, strm_files: bool) {
    let shows = if read_nfo { show_folders(walk.nfo_files.keys()) } else { HashSet::new() };
    let mut owners = HashMap::new();
    let mut extras = Vec::new();
    for file in &mut walk.media {
        if !strm_files && is_strm(&file.path) {
            continue;
        }
        match folders.get(&file.root) {
            Some(FolderKind::Movies) => file.kind = LibraryKind::Movies,
            Some(FolderKind::Shows) => file.kind = LibraryKind::Shows,
            Some(FolderKind::Auto) => {
                file.kind = LibraryKind::Movies;
                if file.extra.is_some() {
                    extras.push(file);
                } else if let Some(root) = episode_root(&file.path, &file.root, &shows) {
                    if let Some(dir) = show_dir(&file.path, root) {
                        owners.entry(dir).or_insert_with(|| root.to_owned());
                    }
                    file.naming_root = (root != file.root).then(|| root.to_owned());
                    file.kind = LibraryKind::Shows;
                }
            }
            None => {}
        }
    }
    // Trailers often lack an episode number. Use the show's actual
    // directory, independent of whether the extra was listed first.
    for file in extras {
        let extra = file.extra.as_ref().unwrap();
        if let Some(root) = extra.owner_dir.ancestors().find_map(|dir| owners.get(dir)) {
            file.naming_root = (*root != file.root).then(|| root.clone());
            file.kind = LibraryKind::Shows;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loose_videos_need_a_season_and_episode_or_a_show_folder() {
        let root = Path::new("docs");
        let shows = HashSet::new();
        for movie in
            ["1917 (2019)", "Film - 02", "2020.09.11", "4K 3840x2160", "Chapter 2", "10x10 (2018)", "10x10.2018.1080p"]
        {
            assert_eq!(episode_root(&root.join(format!("{movie}.strm")), root, &shows), None);
        }
        for episode in ["Show S01E02", "Show 1x02", "Show Season 1 Episode 2"] {
            let path = root.join("Group").join(format!("{episode}.mkv"));
            assert_eq!(episode_root(&path, root, &shows), path.parent());
        }
        let nested = root.join("Group/Show/Season 02/01.mkv");
        assert_eq!(episode_root(&nested, root, &shows), Some(root.join("Group").as_path()));
        // A film's folder that starts as a season's does.
        let film = "S21 The Khmer Rouge (2003)/S21 The Khmer Rouge (2003).mkv";
        for path in [film, "Specials/Film (2001).mkv", "Season 1/01.mkv"] {
            assert_eq!(episode_root(&root.join(path), root, &shows), None, "{path}");
        }
        assert_eq!(episode_root(&root.join("Group").join(film), root, &shows), None);
        for path in ["Season 1/S01E02.mkv", "S01/Show 1x02.mkv"] {
            assert_eq!(episode_root(&root.join(path), root, &shows), Some(root), "{path}");
        }
        let plain = "Group/S21 The Khmer Rouge/S21 The Khmer Rouge.mkv";
        assert_eq!(episode_root(&root.join(plain), root, &shows), None);
        for path in [
            "S02/Pilot.mkv",
            "S02 1080p/Pilot.mkv",
            "S02 Complete/01.mkv",
            "S02 Complete/Pilot.mkv",
            "S01 Book One/Episode 01.mkv",
            "S01 Book One (2005)/E01.mkv",
            "S01 Land of Waves/Show - 01.mkv",
            "Specials/Pilot.mkv",
            "1x05 - 1969.mkv",
        ] {
            assert_eq!(episode_root(&root.join("Show").join(path), root, &shows), Some(root), "{path}");
        }
        let marker = root.join("Group/Show");
        let path = marker.join("Pilot.mkv");
        assert_eq!(episode_root(&path, root, &shows), None);
        assert_eq!(episode_root(&path, root, &HashSet::from([marker.clone()])), marker.parent());
    }
}
