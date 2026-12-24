// Included by the build scripts of the three programs: gives them the icon that Explorer and the
// taskbar show. The linker takes compiled resources directly, so no resource compiler is needed.

fn main() {
    let icon = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/glyphwall.ico");
    println!("cargo:rerun-if-changed={icon}");
    println!("cargo:rerun-if-changed=build.rs");
    let for_msvc = std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc");
    if !for_msvc {
        return;
    }
    let ico = std::fs::read(icon).expect("assets/glyphwall.ico");
    let out = std::path::Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("icon.res");
    std::fs::write(&out, resources(&ico)).expect("icon.res");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

/// Rewrites an .ico file as a .res file: one resource per picture and a directory of them.
fn resources(ico: &[u8]) -> Vec<u8> {
    const ICON: u16 = 3;
    const GROUP: u16 = 14;
    let word = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let long = |at: usize| u32::from_le_bytes([ico[at], ico[at + 1], ico[at + 2], ico[at + 3]]) as usize;
    let mut out = Vec::new();
    // Every .res file starts with an empty entry.
    entry(&mut out, 0, 0, &[]);
    let mut group = ico[..6].to_vec();
    for i in 0..word(4) {
        let at = 6 + 16 * i as usize;
        let (size, start) = (long(at + 8), long(at + 12));
        entry(&mut out, ICON, i + 1, &ico[start..start + size]);
        // The same description, but with the number of the resource in place of the offset.
        group.extend(&ico[at..at + 12]);
        group.extend((i + 1).to_le_bytes());
    }
    entry(&mut out, GROUP, 1, &group);
    out
}

fn entry(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for name in [kind, id] {
        out.extend([0xff, 0xff]);
        out.extend(name.to_le_bytes());
    }
    out.extend([0; 4]);
    // Moveable, pure, discardable; language neutral. The empty entry has no flags.
    out.extend((if kind == 0 { 0u16 } else { 0x1030 }).to_le_bytes());
    out.extend([0; 10]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}
