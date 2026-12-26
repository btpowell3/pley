//! Where the system's faces are, for the scripts the app's own don't have: the folder Windows keeps
//! them in, or, on a console that shows an app nothing there, the files DirectWrite reads them from.

use std::path::{Path, PathBuf};

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory3, IDWriteFontFile, IDWriteLocalFontFileLoader,
};
use windows::core::{Interface, Result};

const FOLDER: &str = "C:\\Windows\\Fonts";
/// The longest path read, in UTF-16 units.
const PATH_MOST: u32 = 1024;

/// The folder, or the files one by one.
pub fn places() -> Vec<PathBuf> {
    let folder = PathBuf::from(FOLDER);
    if holds_something(&folder) {
        return vec![folder];
    }
    let files = files().inspect_err(|e| log::warn!("the system's fonts aren't known: {e}")).unwrap_or_default();
    log::info!("the fonts' folder shows nothing; the system reads {} files", files.len());
    files
}

fn holds_something(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|mut entries| entries.any(|entry| entry.is_ok()))
}

/// The files of every face the system draws with.
fn files() -> Result<Vec<PathBuf>> {
    // SAFETY: makes an object of its own; the interface is the one asked for.
    let factory: IDWriteFactory3 = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    // SAFETY: a call on that object.
    let set = unsafe { factory.GetSystemFontSet()? };
    // SAFETY: as above.
    let count = unsafe { set.GetFontCount() };
    let mut files = Vec::new();
    for at in 0..count {
        // SAFETY: `at` is one of the set's.
        let file = unsafe { set.GetFontFaceReference(at).and_then(|face| face.GetFontFile()) };
        // A face from the cloud, not on the console yet, has none.
        files.extend(file.and_then(|file| path_of(&file)).ok());
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn path_of(file: &IDWriteFontFile) -> Result<PathBuf> {
    let (mut key, mut size) = (std::ptr::null_mut(), 0);
    // SAFETY: the key belongs to `file`, which outlives its use here, and is read by the loader that
    // made it.
    unsafe {
        file.GetReferenceKey(&mut key, &mut size)?;
        let loader: IDWriteLocalFontFileLoader = file.GetLoader()?.cast()?;
        let length = loader.GetFilePathLengthFromKey(key, size)?.min(PATH_MOST);
        let mut path = vec![0u16; length as usize + 1];
        loader.GetFilePathFromKey(key, size, &mut path)?;
        Ok(PathBuf::from(String::from_utf16_lossy(&path[..length as usize])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directwrite_names_the_files_the_folder_holds() {
        let files = files().unwrap();
        let within = |f: &&PathBuf| f.to_string_lossy().to_lowercase().starts_with(&FOLDER.to_lowercase());
        assert!(files.iter().filter(within).count() > 10, "{files:?}");
        assert!(files.iter().all(|f| f.is_file()), "{files:?}");
        assert_eq!(places(), [PathBuf::from(FOLDER)]);
    }
}
