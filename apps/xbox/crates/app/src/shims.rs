//! Six functions Rust's standard library calls that Windows doesn't offer apps from the Store,
//! made from ones it does. The library reaches each through an import (`__imp_…`), so defining
//! the imports here keeps the functions out of the app's list of what it uses, which the Store
//! checks.

#![allow(non_upper_case_globals)]

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows::Win32::Foundation::{ERROR_HANDLE_EOF, GetLastError, WIN32_ERROR};

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(algorithm: *mut c_void, buffer: *mut u8, len: u32, flags: u32) -> i32;
}

/// `BCRYPT_USE_SYSTEM_PREFERRED_RNG`.
const PREFERRED: u32 = 2;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadFile(file: *mut c_void, buffer: *mut c_void, len: u32, read: *mut u32, overlapped: *mut Overlapped) -> i32;
    fn WriteFile(
        file: *mut c_void,
        buffer: *const c_void,
        len: u32,
        written: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn GetFinalPathNameByHandleW(file: *mut c_void, path: *mut u16, len: u32, flags: u32) -> u32;
}

/// `OPEN_EXISTING`.
const EXISTING: u32 = 3;
/// `FILE_FLAG_BACKUP_SEMANTICS`, without which no folder opens, and `FILE_FLAG_OPEN_REPARSE_POINT`:
/// a link itself, not what it leads to.
const FOLDER_OR_LINK: u32 = 0x0200_0000 | 0x0020_0000;
/// `INVALID_HANDLE_VALUE`.
const NO_FILE: isize = -1;
/// `FILE_NAME_OPENED`: the path as it was opened. Another form asks for the folders above, which an
/// app may not read.
const AS_OPENED: u32 = 8;

/// `OVERLAPPED`.
#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: *mut c_void,
}

/// `IO_STATUS_BLOCK`.
#[repr(C)]
pub struct IoStatus {
    status: isize,
    information: usize,
}

/// `UNICODE_STRING`.
#[repr(C)]
pub struct Name {
    /// In bytes.
    len: u16,
    capacity: u16,
    text: *const u16,
}

/// `OBJECT_ATTRIBUTES`.
#[repr(C)]
pub struct Object {
    len: u32,
    folder: *mut c_void,
    name: *const Name,
    attributes: u32,
    security: *const c_void,
    quality: *const c_void,
}

/// `STATUS_END_OF_FILE`.
const END_OF_FILE: i32 = 0xC000_0011_u32 as i32;
/// `STATUS_NOT_SUPPORTED`.
const NOT_SUPPORTED: i32 = 0xC000_00BB_u32 as i32;

/// The random bytes behind every `HashMap`. The library counts on them, as the function this stands
/// for never fails.
unsafe extern "system" fn process_prng(buffer: *mut u8, len: usize) -> i32 {
    let mut at = 0;
    while at < len {
        let n = (len - at).min(1 << 20);
        // SAFETY: the caller's buffer holds `len` bytes, of which `n` from `at` are left.
        if unsafe { BCryptGenRandom(null_mut(), buffer.add(at), n as u32, PREFERRED) } < 0 {
            std::process::abort();
        }
        at += n;
    }
    1
}

/// A Win32 error as the status [`to_dos_error`] turns back into it.
fn status_of(error: WIN32_ERROR) -> i32 {
    (0xC007_0000 | (error.0 & 0xFFFF)) as i32
}

unsafe extern "system" fn to_dos_error(status: i32) -> u32 {
    if status >= 0 { 0 } else { status as u32 & 0xFFFF }
}

/// `NtReadFile` and `NtWriteFile`, which take the same.
type NtIo = unsafe extern "system" fn(
    file: *mut c_void,
    event: *mut c_void,
    routine: *mut c_void,
    context: *mut c_void,
    status: *mut IoStatus,
    buffer: *mut c_void,
    len: u32,
    offset: *const i64,
    key: *const u32,
) -> i32;

/// Fills `status` as the call would have and returns its status.
unsafe fn finish(ok: i32, bytes: u32, status: *mut IoStatus) -> i32 {
    // SAFETY: called right after the call that failed.
    let code = match if ok != 0 { WIN32_ERROR(0) } else { unsafe { GetLastError() } } {
        WIN32_ERROR(0) => 0,
        ERROR_HANDLE_EOF => END_OF_FILE,
        e => status_of(e),
    };
    // SAFETY: the caller's status block.
    unsafe {
        (*status).status = code as isize;
        (*status).information = bytes as usize;
    }
    code
}

unsafe fn overlapped(offset: *const i64, event: *mut c_void) -> Option<Overlapped> {
    if offset.is_null() {
        return None;
    }
    // SAFETY: not null: the caller's offset.
    let at = unsafe { *offset } as u64;
    Some(Overlapped { internal: 0, internal_high: 0, offset: at as u32, offset_high: (at >> 32) as u32, event })
}

unsafe extern "system" fn nt_read(
    file: *mut c_void,
    event: *mut c_void,
    _routine: *mut c_void,
    _context: *mut c_void,
    status: *mut IoStatus,
    buffer: *mut c_void,
    len: u32,
    offset: *const i64,
    _key: *const u32,
) -> i32 {
    let mut read = 0;
    // SAFETY: the caller's arguments, passed on; the standard library opens files synchronously,
    // so the call is over when it returns.
    unsafe {
        let mut at = overlapped(offset, event);
        let at = at.as_mut().map_or(null_mut(), std::ptr::from_mut);
        let ok = ReadFile(file, buffer, len, &mut read, at);
        finish(ok, read, status)
    }
}

unsafe extern "system" fn nt_write(
    file: *mut c_void,
    event: *mut c_void,
    _routine: *mut c_void,
    _context: *mut c_void,
    status: *mut IoStatus,
    buffer: *mut c_void,
    len: u32,
    offset: *const i64,
    _key: *const u32,
) -> i32 {
    let mut written = 0;
    // SAFETY: as in `nt_read`.
    unsafe {
        let mut at = overlapped(offset, event);
        let at = at.as_mut().map_or(null_mut(), std::ptr::from_mut);
        let ok = WriteFile(file, buffer, len, &mut written, at);
        finish(ok, written, status)
    }
}

/// `NtOpenFile`.
type NtOpen = unsafe extern "system" fn(
    file: *mut *mut c_void,
    access: u32,
    object: *const Object,
    status: *mut IoStatus,
    share: u32,
    options: u32,
) -> i32;

/// Opens a file by its name in an open folder, which is how `remove_dir_all` goes through one.
unsafe extern "system" fn nt_open(
    file: *mut *mut c_void,
    access: u32,
    object: *const Object,
    status: *mut IoStatus,
    share: u32,
    _options: u32,
) -> i32 {
    // SAFETY: the caller's folder and name, which it keeps for the call, and its places for the file
    // and the status.
    unsafe {
        let Object { folder, name, .. } = *object;
        let mut path = vec![0; 512];
        let mut len = GetFinalPathNameByHandleW(folder, path.as_mut_ptr(), path.len() as u32, AS_OPENED) as usize;
        if len > path.len() {
            path.resize(len, 0);
            len = GetFinalPathNameByHandleW(folder, path.as_mut_ptr(), path.len() as u32, AS_OPENED) as usize;
        }
        if len == 0 {
            return finish(0, 0, status);
        }
        path.truncate(len);
        path.push(u16::from(b'\\'));
        path.extend_from_slice(std::slice::from_raw_parts((*name).text, usize::from((*name).len) / 2));
        path.push(0);
        let opened = CreateFileW(path.as_ptr(), access, share, null(), EXISTING, FOLDER_OR_LINK, null_mut());
        if opened as isize == NO_FILE {
            return finish(0, 0, status);
        }
        *file = opened;
        finish(1, 0, status)
    }
}

/// `NtQueryVolumeInformationFile`.
type NtQueryVolume = unsafe extern "system" fn(
    file: *mut c_void,
    status: *mut IoStatus,
    buffer: *mut c_void,
    len: u32,
    class: i32,
) -> i32;

/// What kind of device a file is on, which the library asks (from Rust 1.101 on) to tell a terminal.
/// An app has none, and the library takes no answer for that.
unsafe extern "system" fn nt_query_volume(
    _file: *mut c_void,
    _status: *mut IoStatus,
    _buffer: *mut c_void,
    _len: u32,
    _class: i32,
) -> i32 {
    NOT_SUPPORTED
}

// SAFETY: each has the signature its name's import has; nothing else defines these names, since
// the app links none of the libraries that would.
#[unsafe(no_mangle)]
#[used]
pub static __imp_ProcessPrng: unsafe extern "system" fn(*mut u8, usize) -> i32 = process_prng;
#[unsafe(no_mangle)]
#[used]
pub static __imp_RtlNtStatusToDosError: unsafe extern "system" fn(i32) -> u32 = to_dos_error;
#[unsafe(no_mangle)]
#[used]
pub static __imp_NtReadFile: NtIo = nt_read;
#[unsafe(no_mangle)]
#[used]
pub static __imp_NtWriteFile: NtIo = nt_write;
#[unsafe(no_mangle)]
#[used]
pub static __imp_NtOpenFile: NtOpen = nt_open;
#[unsafe(no_mangle)]
#[used]
pub static __imp_NtQueryVolumeInformationFile: NtQueryVolume = nt_query_volume;

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::windows::fs::FileExt;

    #[test]
    fn files_read_write_and_end_through_them() {
        let path = std::env::temp_dir().join(format!("pley-xbox-shims-{}", std::process::id()));
        let mut file = File::options().create(true).truncate(true).read(true).write(true).open(&path).unwrap();
        file.write_all(b"0123456789").unwrap();
        file.seek_write(b"ab", 4).unwrap();
        file.seek(SeekFrom::Start(3)).unwrap();
        let mut rest = String::new();
        file.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "3ab6789");
        let mut part = [0; 4];
        assert_eq!(file.seek_read(&mut part, 8).unwrap(), 2);
        assert_eq!(file.seek_read(&mut part, 10).unwrap(), 0, "the end isn't an error");
        drop(file);
        let mut closed = File::open(&path).unwrap();
        let error = closed.write(b"x").unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_folder_goes_with_all_that_is_in_it() {
        let root = std::env::temp_dir().join(format!("pley-xbox-shims-folder-{}", std::process::id()));
        // A path longer than 260 letters, and names that aren't plain ones.
        let deep = root.join("é ü").join("x".repeat(120)).join("y".repeat(120));
        std::fs::create_dir_all(&deep).unwrap();
        for folder in [&root, &root.join("é ü"), &deep] {
            for file in ["a.json", "日本.bin", "b"] {
                std::fs::write(folder.join(file), file).unwrap();
            }
        }
        std::fs::remove_dir_all(&root).unwrap();
        assert!(!root.exists());
        assert_eq!(std::fs::remove_dir_all(&root).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn nothing_is_a_terminal() {
        use std::ptr::null_mut;
        // SAFETY: it reads and writes nothing.
        let status = unsafe { super::__imp_NtQueryVolumeInformationFile(null_mut(), null_mut(), null_mut(), 0, 4) };
        assert!(status < 0, "the library reads an answer that isn't there");
    }

    #[test]
    fn random_bytes_come_in_any_length() {
        let mut bytes = vec![0u8; (1 << 20) + 7];
        // SAFETY: the buffer's own length.
        assert_eq!(unsafe { super::process_prng(bytes.as_mut_ptr(), bytes.len()) }, 1);
        assert!(bytes[1 << 20..].iter().any(|b| *b != 0) && bytes[..16].iter().any(|b| *b != 0));
    }
}
