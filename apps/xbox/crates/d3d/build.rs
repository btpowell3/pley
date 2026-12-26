//! Compiles `quad.hlsl` into the crate, so the app ships no shader compiler and starts without
//! compiling anything.

use std::path::Path;
use std::{env, fs, slice};

use windows::Win32::Graphics::Direct3D::Fxc::{
    D3DCOMPILE_ENABLE_STRICTNESS, D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCOMPILE_WARNINGS_ARE_ERRORS, D3DCompile,
};
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::core::PCSTR;

const SOURCE: &str = "src/quad.hlsl";

fn main() {
    println!("cargo:rerun-if-changed={SOURCE}");
    println!("cargo:rerun-if-changed=build.rs");
    let source = fs::read(SOURCE).expect("quad.hlsl is there");
    let out = env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    for (entry, target) in
        [(c"vertex", c"vs_4_0"), (c"coverage", c"ps_4_0"), (c"picture_fill", c"ps_4_0"), (c"picture_masked", c"ps_4_0")]
    {
        let name = entry.to_str().expect("an ASCII name");
        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        // SAFETY: the source is `source.len()` bytes; the names are NUL-terminated.
        let compiled = unsafe {
            D3DCompile(
                source.as_ptr().cast(),
                source.len(),
                PCSTR(c"quad.hlsl".as_ptr().cast()),
                None,
                None,
                PCSTR(entry.as_ptr().cast()),
                PCSTR(target.as_ptr().cast()),
                D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3 | D3DCOMPILE_WARNINGS_ARE_ERRORS,
                0,
                &mut code,
                Some(&mut errors),
            )
        };
        if let Err(e) = compiled {
            let said = errors.map(|b| String::from_utf8_lossy(bytes(&b)).into_owned()).unwrap_or_default();
            panic!("{SOURCE}, {name}: {e}\n{said}");
        }
        let code = code.expect("a compiled shader");
        fs::write(Path::new(&out).join(format!("{name}.cso")), bytes(&code)).expect("the shader is written");
    }
}

fn bytes(blob: &ID3DBlob) -> &[u8] {
    // SAFETY: a blob's pointer and size, which live as long as it does.
    unsafe {
        let start = blob.GetBufferPointer().cast::<u8>();
        if start.is_null() { &[] } else { slice::from_raw_parts(start.cast_const(), blob.GetBufferSize()) }
    }
}
