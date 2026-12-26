//! Checks on the app's binary, read from the Windows program itself: what an app from the Store
//! must be marked with, and which functions it calls.

use std::collections::{BTreeMap, BTreeSet};

use object::LittleEndian as LE;
use object::pe;
use object::read::pe::{ImageOptionalHeader, PeFile64};
use object::read::{NameOrOrdinal, Object};

use xtask::Result;

use crate::apis::Apis;

/// The most the binary may weigh. Raised only in the commit that needs more, saying why.
pub const SIZE_BUDGET: u64 = 24 * 1024 * 1024;

/// How every app from the Store is linked, and what the console's loader wants.
const MARKS: &[(pe::DllFlags, &str)] = &[
    (pe::IMAGE_DLLCHARACTERISTICS_APPCONTAINER, "/APPCONTAINER"),
    (pe::IMAGE_DLLCHARACTERISTICS_NX_COMPAT, "/NXCOMPAT"),
    (pe::IMAGE_DLLCHARACTERISTICS_DYNAMIC_BASE, "/DYNAMICBASE"),
    (pe::IMAGE_DLLCHARACTERISTICS_HIGH_ENTROPY_VA, "/HIGHENTROPYVA"),
];

/// The functions the binary takes from each library, `#7` for one it takes by number.
pub type Imports = BTreeMap<String, BTreeSet<String>>;

/// The binary's imports, those loaded late included; the libraries in small letters.
pub fn imports(data: &[u8]) -> Result<Imports> {
    let mut found = Imports::new();
    for import in PeFile64::parse(data)?.imports()? {
        let import = import?;
        let function = match import.name() {
            NameOrOrdinal::Name(name) => String::from_utf8_lossy(name).into_owned(),
            NameOrOrdinal::Ordinal(number) => format!("#{number}"),
        };
        let library = String::from_utf8_lossy(import.library()).to_ascii_lowercase();
        found.entry(library).or_default().insert(function);
    }
    Ok(found)
}

/// Checks the binary: a 64-bit Windows app that is marked to run in an app container, calls only
/// functions `apis` has and none from a library a console may lack, has no section that can be
/// written and run or that programs share, names none of `private_paths` (the build machine's
/// folders, which `--remap-path-prefix` replaces) and fits `budget`.
pub fn check(data: &[u8], apis: &Apis, private_paths: &[String], budget: u64) -> Result<Vec<String>> {
    let file = PeFile64::parse(data)?;
    let mut wrong = Vec::new();
    let headers = file.nt_headers();
    if headers.file_header.machine.get(LE) != pe::IMAGE_FILE_MACHINE_AMD64 {
        wrong.push("it isn't built for x64, the only processor an Xbox app has".to_owned());
    }
    if headers.optional_header.subsystem() != pe::IMAGE_SUBSYSTEM_WINDOWS_GUI {
        wrong.push("it isn't a window's program (#![windows_subsystem = \"windows\"])".to_owned());
    }
    let marks = headers.optional_header.dll_characteristics();
    for (mark, option) in MARKS {
        if !marks.contains(*mark) {
            wrong.push(format!("it isn't linked with {option}"));
        }
    }
    for section in file.section_table().iter() {
        let flags = section.characteristics.get(LE);
        let name = String::from_utf8_lossy(section.raw_name()).into_owned();
        if flags.contains(pe::IMAGE_SCN_MEM_WRITE | pe::IMAGE_SCN_MEM_EXECUTE) {
            wrong.push(format!("its section {name} can be both written and run"));
        }
        if flags.contains(pe::IMAGE_SCN_MEM_SHARED) {
            wrong.push(format!("its section {name} is shared between programs"));
        }
    }
    for (library, functions) in imports(data)? {
        if optional(&library) {
            wrong.push(format!("it doesn't start on a Windows without {library}, which is optional ({functions:?})"));
        }
        for function in functions.iter().filter(|f| !apis.has(&library, f)) {
            wrong.push(format!("it calls {library}'s {function}, which {}", apis.refusal(&library)));
        }
    }
    for path in private_paths {
        // The paths a compiler records are UTF-8, those of Windows' own functions UTF-16.
        let wide: Vec<u8> = path.encode_utf16().flat_map(u16::to_le_bytes).collect();
        if contains(data, path.as_bytes()) || contains(data, &wide) {
            wrong.push(format!("it names this machine's {path}: build it with `cargo xtask build`"));
        }
    }
    if data.len() as u64 > budget {
        wrong.push(format!("it is {} bytes, over the budget of {budget}", data.len()));
    }
    Ok(wrong)
}

/// Whether a library is an extension API set, which Windows doesn't promise on every device. The
/// Store allows some, but a program that needs one that isn't there is never started.
fn optional(library: &str) -> bool {
    library.starts_with("ext-")
}

fn contains(data: &[u8], text: &[u8]) -> bool {
    data.windows(text.len()).any(|w| w == text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This test's own program: a Windows one, though no app.
    fn this_program() -> Vec<u8> {
        std::fs::read(std::env::current_exe().unwrap()).unwrap()
    }

    #[test]
    fn reads_a_programs_imports() {
        let found = imports(&this_program()).unwrap();
        assert!(found["kernel32.dll"].contains("CreateFileW"), "{found:?}");
        assert!(found.values().all(|f| !f.is_empty()));
    }

    #[test]
    fn finds_what_the_store_would_refuse() {
        let apis = Apis::parse("kernel32.dll: CreateFileW\n");
        let here = format!("{}{}", env!("CARGO_MANIFEST_DIR"), "\\src");
        let wrong = check(&this_program(), &apis, &[here], 1024).unwrap();
        let has = |part: &str| assert!(wrong.iter().any(|w| w.contains(part)), "{part}: {wrong:?}");
        has("/APPCONTAINER");
        has("isn't a window's program");
        has("over the budget of 1024");
        has("kernel32.dll's CloseHandle");
        assert!(!wrong.iter().any(|w| w.contains("CreateFileW") || w.contains("/NXCOMPAT")), "{wrong:?}");
        assert!(check(b"not a program", &apis, &[], 1024).is_err());
    }

    #[test]
    fn a_library_a_console_may_lack_is_one() {
        assert!(optional("ext-ms-win-uiacore-l1-1-1.dll"));
        assert!(!optional("api-ms-win-core-com-l1-1-0.dll") && !optional("uiautomationcore.dll"));
    }

    #[test]
    fn finds_text_of_either_width() {
        assert!(contains(b"a c:\\x b", b"c:\\x"));
        assert!(!contains(b"a", b"c:\\x"));
    }
}
