//! Links the app for the Universal Windows Platform: marked to run in an app container, and
//! against the platform's own API sets rather than the desktop's libraries.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-link-arg-bins=/APPCONTAINER");
    // WindowsApp.lib names every function an app may call; what it doesn't name fails to link. UI
    // Automation's come first from their own library, which every device has: WindowsApp.lib takes
    // one of them from an optional set, without which the app wouldn't start.
    println!("cargo:rustc-link-lib=dylib=uiautomationcore");
    println!("cargo:rustc-link-lib=dylib=WindowsApp");
}
