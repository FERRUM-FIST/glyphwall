//! Guards the most important promise: no image or video decoder ever reaches the daemon.

use std::process::Command;

#[test]
fn the_daemon_links_no_decoder() {
    let tree = Command::new(env!("CARGO"))
        .args(["tree", "-p", "glyphwalld", "-e", "normal", "--prefix", "none", "--offline"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(tree.status.success(), "{}", String::from_utf8_lossy(&tree.stderr));
    let tree = String::from_utf8(tree.stdout).unwrap();
    assert!(tree.contains("glyphwall-core"), "sanity check:\n{tree}");
    for line in tree.lines() {
        let name = line.split(' ').next().unwrap_or_default();
        let forbidden = ["glyphwall-convert", "glyphwall-ui", "egui", "image", "png", "gif", "image-webp", "zune-jpeg"];
        assert!(!forbidden.contains(&name), "{name} must stay out of the daemon");
        assert!(!name.contains("ffmpeg") && !name.contains("libav"), "{name}");
    }

    let exe = std::fs::read(env!("CARGO_BIN_EXE_glyphwalld")).unwrap();
    for dll in ["mfplat.dll", "mfreadwrite.dll", "avcodec"] {
        let found = exe.windows(dll.len()).any(|w| w.eq_ignore_ascii_case(dll.as_bytes()));
        assert!(!found, "the daemon refers to {dll}");
    }
}
