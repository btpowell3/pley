//! The packages: their files laid out in a folder, then packed, bundled and signed with the Windows
//! SDK's tools (`sign.ps1`).

use std::fs;
use std::path::{Path, PathBuf};

use xtask::Result;
use xtask::workspace::Workspace;

use crate::manifest::Manifest;
use crate::sdk::{powershell, quietly, tool};
use crate::zip::zip;

/// Lays out a package in `folder`, emptied first: the app, its manifest and pictures, the shared
/// assets and the licenses.
pub fn lay_out(ws: &Workspace, binary: &Path, manifest: &Manifest, notices: &str, folder: &Path) -> Result<()> {
    if folder.exists() {
        fs::remove_dir_all(folder)
            .map_err(|e| format!("{}: {e} (close the app that was started from it)", folder.display()))?;
    }
    fs::create_dir_all(folder)?;
    fs::write(folder.join("AppxManifest.xml"), &manifest.0)?;
    copy_folder(&ws.root.join("package/pictures"), &folder.join("pictures"))?;
    // Which picture is for which scale and size. It lists every file there is by now.
    let mut makepri = tool("makepri")?;
    makepri.arg("new").arg("/o").arg("/pr").arg(folder).arg("/cf").arg(ws.root.join("package/priconfig.xml"));
    makepri.arg("/mn").arg(folder.join("AppxManifest.xml")).arg("/of").arg(folder.join("resources.pri"));
    quietly(makepri)?;

    let name = binary.file_name().ok_or("a binary without a name")?;
    fs::copy(binary, folder.join(name)).map_err(|e| format!("{}: {e}", binary.display()))?;
    fs::write(folder.join("NOTICES.txt"), notices)?;
    fs::copy(ws.repo.join("LICENSE"), folder.join("LICENSE.txt"))?;
    fs::copy(ws.repo.join("LICENSING.md"), folder.join("LICENSING.md"))?;
    let shared = ws.repo.join("apps/webos/assets");
    copy_folder(&shared.join("fonts"), &folder.join("assets/fonts"))?;
    copy_folder(&shared.join("licenses"), &folder.join("assets/licenses"))
}

/// Copies all that is in `from`, its folders too.
pub fn copy_folder(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry?;
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if from.is_dir() {
            copy_folder(&from, &to)?;
        } else {
            fs::copy(from, to)?;
        }
    }
    Ok(())
}

/// What a bundle for a console is signed with.
pub enum Signature {
    /// A certificate made for it alone, whose key is gone afterwards.
    Made,
    /// A .pfx file, its password in `XBOX_CERTIFICATE_PASSWORD`.
    Given(PathBuf),
}

/// Packs the folder [`lay_out`] made into the bundle at `path`. Without a signature it is the Store's,
/// which signs what it hands out.
pub fn bundle(
    ws: &Workspace,
    folder: &Path,
    manifest: &Manifest,
    signature: Option<&Signature>,
    path: &Path,
) -> Result<()> {
    // A bundle takes a folder with nothing in it but its packages.
    let packages = folder.with_extension("packages");
    if packages.exists() {
        fs::remove_dir_all(&packages)?;
    }
    fs::create_dir_all(&packages)?;
    let name = path.file_stem().ok_or("a bundle without a name")?.to_string_lossy().into_owned();
    let mut pack = tool("makeappx")?;
    pack.args(["pack", "/o", "/h", "SHA256", "/d"]).arg(folder);
    pack.arg("/p").arg(packages.join(format!("{name}_x64.msix")));
    quietly(pack)?;
    let mut makeappx = tool("makeappx")?;
    let Some(signature) = signature else {
        makeappx.args(["bundle", "/o", "/bv", manifest.version(), "/d"]).arg(&packages).arg("/p").arg(path);
        quietly(makeappx)?;
        return Ok(fs::remove_dir_all(&packages)?);
    };
    let mut sign = powershell();
    sign.arg("-File").arg(ws.root.join("xtask/sign.ps1"));
    sign.arg("-SignTool").arg(tool("signtool")?.get_program()).arg("-MakeAppx").arg(makeappx.get_program());
    sign.arg("-Packages").arg(&packages).arg("-Bundle").arg(path).args(["-Version", manifest.version()]);
    sign.args(["-Publisher", manifest.get("Identity", "Publisher").unwrap_or_default()]);
    if let Signature::Given(certificate) = signature {
        sign.arg("-Certificate").arg(certificate);
    }
    quietly(sign)?;
    Ok(fs::remove_dir_all(&packages)?)
}

/// What Partner Center takes: the bundle, and the binary's symbols, with which it reads the app's
/// crashes.
pub fn upload(bundle: &Path, symbols: &Path, path: &Path) -> Result<()> {
    let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let read = |path: &Path| fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let stem = bundle.file_stem().unwrap_or_default().to_string_lossy();
    let symbols = zip(&[(&name(symbols), &read(symbols)?)])?;
    let upload = zip(&[(&name(bundle), &read(bundle)?), (&format!("{stem}_x64.appxsym"), &symbols)])?;
    Ok(fs::write(path, upload)?)
}
