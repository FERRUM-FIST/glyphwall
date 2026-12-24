//! "Add picture or video" from the tray. Runs in a short-lived process of its own and leaves the
//! decoding to `glyphwall.exe`, so neither shell extensions nor decoders ever reach the daemon.

use glyphwall_core::config::Paths;
use glyphwall_win::{ipc, monitors, tray};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
const TIMEOUT: Duration = Duration::from_secs(5);
const FILTER: &str = "Pictures and videos\0\
    *.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp;*.mp4;*.m4v;*.mov;*.mkv;*.webm;*.avi;*.wmv\0\
    All files\0*.*\0\0";

/// The looks offered in the menu: `(name on the command line, label, converter options)`.
pub const STYLES: [(&str, &str, &[&str]); 3] = [
    ("letters", "As letters", &["--charset", "typeset", "--cell", "8x14", "--contrast", "1.1", "--gamma", "0.85"]),
    ("braille", "As Braille dots, sharpest", &["--charset", "braille"]),
    ("blocks", "As solid blocks, brightest", &["--charset", "blocks", "--cell", "6x12"]),
];
/// No cache: the library already keeps the result.
const COMMON: [&str; 7] =
    ["--color", "full", "--saturation", "1.3", "--fps", "24", "--no-cache"];

/// Asks for a file unless one is given, converts it and shows it. Problems end up in a message box.
pub fn run(style: usize, file: Option<PathBuf>) {
    monitors::enable_dpi_awareness();
    let file = file.or_else(|| {
        tray::pick_file("Add a picture, animation or video", FILTER, None)
    });
    let Some(file) = file else { return };
    if let Err(e) = import(style, &file) {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        tray::show_error(&format!("{name} could not be added.\n\n{e}"));
    }
}

fn import(style: usize, file: &Path) -> Result<(), String> {
    let output = Paths::discover().new_wallpaper(&file.file_stem().unwrap_or_default().to_string_lossy());
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let _ = ipc::request(&format!("notice Converting {name}. It appears when it is ready."), TIMEOUT);

    let converter = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("glyphwall.exe");
    let result = Command::new(&converter)
        .arg("convert")
        .arg(file)
        .arg("--output")
        .arg(&output)
        .args(COMMON)
        .args(STYLES[style].2)
        .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
        .output()
        .map_err(|e| format!("{}: {e}", converter.display()))?;
    if !result.status.success() {
        let text = String::from_utf8_lossy(&result.stderr);
        return Err(text.trim().trim_start_matches("error: ").to_owned());
    }
    // No answer means the daemon was stopped meanwhile; the result waits in the library.
    match ipc::request(&format!("set {}", output.display()), TIMEOUT) {
        Ok(Some(answer)) if answer.starts_with("error: ") => Err(answer[7..].to_owned()),
        _ => Ok(()),
    }
}
