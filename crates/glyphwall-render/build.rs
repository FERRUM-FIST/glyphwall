//! Compiles every shader to DirectX bytecode while GlyphWall is built. On the user's machine a
//! wallpaper then appears at once, where compiling it there took up to two seconds.
//!
//! The options mirror what wgpu's DirectX 12 backend would choose for the one bind group in
//! `lib.rs`. `tests/render.rs` draws every wallpaper both ways and compares the pixels.

use naga::back::hlsl;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let shaders = Path::new("src/shaders");
    println!("cargo:rerun-if-changed=src/shaders");
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets it"));
    let common = std::fs::read_to_string(shaders.join("common.wgsl")).expect("common.wgsl");
    let mut names: Vec<String> = std::fs::read_dir(shaders)
        .expect("the shader folder")
        .filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".wgsl").map(String::from))
        .filter(|n| n != "common")
        .collect();
    names.sort();

    // Nothing to do when building for another system: there is no DirectX there.
    let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    let mut table = String::from("pub const BAKED: &[(&str, &[u8], &[u8])] = &[\n");
    if windows {
        std::thread::scope(|scope| {
            for name in &names {
                let (common, out) = (&common, &out);
                scope.spawn(move || {
                    let body = std::fs::read_to_string(format!("src/shaders/{name}.wgsl")).expect("shader");
                    let [vertex, fragment] = bake(name, &format!("{common}\n{body}"));
                    std::fs::write(out.join(format!("{name}.vs")), vertex).expect("write");
                    std::fs::write(out.join(format!("{name}.fs")), fragment).expect("write");
                });
            }
        });
        for name in &names {
            let file = |stage| format!("include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{name}.{stage}\"))");
            let _ = writeln!(table, "    ({name:?}, {}, {}),", file("vs"), file("fs"));
        }
    }
    table.push_str("];\n");
    std::fs::write(out.join("baked.rs"), table).expect("write");
}

/// Vertex and fragment bytecode of one shader.
fn bake(name: &str, source: &str) -> [Vec<u8>; 2] {
    let module = naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(source)));
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));

    // Uniforms in b0, the cells in t0, the atlas in t1, and wgpu's draw offsets in b1.
    let target = |register| hlsl::BindTarget { register, restrict_indexing: true, ..Default::default() };
    let binding_map = [(0, 0), (1, 0), (2, 1)]
        .into_iter()
        .map(|(binding, register)| (naga::ResourceBinding { group: 0, binding }, target(register)))
        .collect();
    let options = hlsl::Options {
        shader_model: hlsl::ShaderModel::V5_1,
        binding_map,
        fake_missing_bindings: false,
        special_constants_binding: Some(target(1)),
        ..Default::default()
    };

    [("vs_main", naga::ShaderStage::Vertex, "vs_5_1"), ("fs_main", naga::ShaderStage::Fragment, "ps_5_1")]
        .map(|(entry, stage, profile)| {
            let pipeline = hlsl::PipelineOptions { entry_point: Some((stage, entry.into())), ..Default::default() };
            let mut text = String::new();
            // The vertex shader has to know what the fragment shader reads, so the two fit.
            let fragment = hlsl::FragmentEntryPoint::new(&module, "fs_main").filter(|_| stage == naga::ShaderStage::Vertex);
            let written = hlsl::Writer::new(&mut text, &options, &pipeline)
                .write(&module, &info, fragment.as_ref())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let index = module.entry_points.iter().position(|e| e.name == entry).expect("entry point");
            // With one entry point asked for, it is the only one reported.
            let reported = written.entry_point_names.get(index).or_else(|| written.entry_point_names.first());
            let hlsl_name = match reported.expect("entry point") {
                Ok(n) => n.clone(),
                Err(e) => panic!("{name}: {e}"),
            };
            compile(name, &text, &hlsl_name, profile)
        })
}

#[cfg(windows)]
fn compile(name: &str, source: &str, entry: &str, profile: &str) -> Vec<u8> {
    use std::ffi::CString;
    use windows::core::PCSTR;
    use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_ENABLE_STRICTNESS};
    let entry = CString::new(entry).expect("no zero byte");
    let profile = CString::new(profile).expect("no zero byte");
    let (mut code, mut errors) = (None, None);
    // SAFETY: the source and both names outlive the call; the blobs are read within their sizes.
    unsafe {
        let done = D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(entry.as_ptr().cast()),
            PCSTR(profile.as_ptr().cast()),
            D3DCOMPILE_ENABLE_STRICTNESS,
            0,
            &mut code,
            Some(&mut errors),
        );
        let bytes = |b: &windows::Win32::Graphics::Direct3D::ID3DBlob| {
            std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()).to_vec()
        };
        if let Err(e) = done {
            let why = errors.as_ref().map(|b| String::from_utf8_lossy(&bytes(b)).into_owned());
            panic!("{name}: {e} {}", why.unwrap_or_default());
        }
        bytes(&code.expect("compiled"))
    }
}

#[cfg(not(windows))]
fn compile(_: &str, _: &str, _: &str, _: &str) -> Vec<u8> {
    Vec::new()
}
