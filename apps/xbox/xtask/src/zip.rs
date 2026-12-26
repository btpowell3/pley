//! A zip archive in memory, which is what a Store upload and its symbols are.

use std::io::Write as _;

use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};

use xtask::Result;

/// 1 January 1980, the first date the format has: the same files give the same bytes.
const DATE: u16 = (1 << 5) | 1;
/// The version of the format that has what is used here, 2.0.
const VERSION: u16 = 20;
const DEFLATE: u16 = 8;
/// The names are UTF-8.
const UTF8: u16 = 1 << 11;

/// An archive of `files`, each a name and its bytes.
pub fn zip(files: &[(&str, &[u8])]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for (name, data) in files {
        let mut crc = Crc::new();
        crc.update(data);
        let mut deflated = DeflateEncoder::new(Vec::new(), Compression::best());
        deflated.write_all(data)?;
        let deflated = deflated.finish()?;
        // What the file's own header and the directory both say of it.
        let mut about = Vec::new();
        for field in [VERSION, UTF8, DEFLATE, 0, DATE] {
            about.extend(field.to_le_bytes());
        }
        for field in [crc.sum(), size(deflated.len())?, size(data.len())?] {
            about.extend(field.to_le_bytes());
        }
        about.extend(u16::try_from(name.len())?.to_le_bytes());
        about.extend([0; 2]);

        directory.extend(b"PK\x01\x02");
        directory.extend(VERSION.to_le_bytes());
        directory.extend(&about);
        directory.extend([0; 10]);
        directory.extend(size(out.len())?.to_le_bytes());
        directory.extend(name.as_bytes());

        out.extend(b"PK\x03\x04");
        out.extend(&about);
        out.extend(name.as_bytes());
        out.extend(deflated);
    }
    let (count, start) = (u16::try_from(files.len())?, size(out.len())?);
    out.extend(&directory);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend(size(directory.len())?.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    Ok(out)
}

/// A size or a place as the format writes them, below 4 GB.
fn size(n: usize) -> Result<u32> {
    Ok(u32::try_from(n)?)
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn windows_reads_it_back() {
        let dir = std::env::temp_dir().join(format!("pley-xbox-zip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let long = b"the same line\n".repeat(5000);
        let archive = zip(&[("a.txt", &long), ("b.bin", &[0, 255, 7]), ("empty", b"")]).unwrap();
        assert!(archive.len() < long.len() / 10, "deflated");
        std::fs::write(dir.join("t.zip"), &archive).unwrap();
        // Windows' own tar, not another on PATH that knows no zip.
        let tar = std::path::Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32").join("tar.exe");
        let done = Command::new(tar).current_dir(&dir).args(["-xf", "t.zip"]).output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), long);
        assert_eq!(std::fs::read(dir.join("b.bin")).unwrap(), [0, 255, 7]);
        assert_eq!(std::fs::read(dir.join("empty")).unwrap(), b"");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
