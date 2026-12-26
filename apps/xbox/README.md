# Pley for Xbox

A native app for Xbox One and Xbox Series consoles: Rust, on the Universal
Windows Platform, with the screens and player of the
[LG TV app](../webos). [docs/XBOX.md](../../docs/XBOX.md) says how to
install, use, build and publish it.

On Windows, with Rust, the MSVC build tools and the Windows SDK, from
PowerShell in this folder:

```powershell
cargo xtask install --debug -- --fixtures   # on this computer, with a fake server
cargo test --workspace
cargo xtask build; cargo xtask check; cargo xtask package --no-build   # for a console
```

It is under the AGPL-3.0 with the app store permission, as all of Pley is
([LICENSE](../../LICENSE), [LICENSING.md](../../LICENSING.md)).
