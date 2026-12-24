//! A tiny append-only log for problems. A healthy daemon never writes to disk.

use glyphwall_core::config::Paths;
use std::fs::{self, File};
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_BYTES: u64 = 256 << 10;

pub fn write(message: &str) {
    let path = Paths::discover().log();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(mut file) = File::options().create(true).append(true).open(path) {
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = writeln!(file, "[{secs}] {message}");
    }
}

/// Starts over once the file has grown too large.
pub fn rotate() {
    let path = Paths::discover().log();
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = fs::remove_file(path);
    }
}
