//! Writes the icon of the programs and the picture in the README from the one drawing in
//! `glyphwall_core::logo`:
//!
//! cargo run --release -p glyphwall-convert --example logo -- assets

use glyphwall_core::logo;
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use std::path::Path;

fn png(size: usize) -> Result<Vec<u8>, image::ImageError> {
    let mut out = Vec::new();
    PngEncoder::new(&mut out).write_image(&logo::rgba(size, true), size as u32, size as u32, ExtendedColorType::Rgba8)?;
    Ok(out)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = std::env::args().nth(1).ok_or("usage: logo FOLDER")?;
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder)?;
    let sizes = [16usize, 20, 24, 32, 40, 48, 64, 256];
    let pictures = sizes.map(png).into_iter().collect::<Result<Vec<_>, _>>()?;

    // An .ico file: a directory of sizes, then the pictures.
    let mut icon = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut offset = 6 + 16 * sizes.len();
    for (size, picture) in sizes.iter().zip(&pictures) {
        // 256 is written as 0.
        icon.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        icon.extend((picture.len() as u32).to_le_bytes());
        icon.extend((offset as u32).to_le_bytes());
        offset += picture.len();
    }
    icon.extend(pictures.concat());
    std::fs::write(folder.join("glyphwall.ico"), icon)?;
    std::fs::write(folder.join("logo.png"), png(512)?)?;
    Ok(())
}
