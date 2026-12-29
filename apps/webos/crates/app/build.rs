//! Puts one function of the program where the TV's libraries find it. LG's media library makes its
//! pipeline with `gst_pipeline_new`, which the loader looks for in the program before GStreamer:
//! the app's own player catches the pipeline there (`pley-webos`, `starfish/catch.rs`). A program
//! exports nothing by itself.

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target = |name: &str| env::var(format!("CARGO_CFG_TARGET_{name}")).unwrap_or_default();
    if env::var_os("CARGO_FEATURE_TV").is_none() || target("OS") != "linux" || target("ARCH") != "arm" {
        return;
    }
    let list = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR")).join("exports");
    fs::write(&list, "{ gst_pipeline_new; };\n").expect("OUT_DIR can be written to");
    println!("cargo:rustc-link-arg-bins=-Wl,--dynamic-list={}", list.display());
}
