//! Wallpapers that come as a zip file, including "web" ones: a page of scripts drawn around a photo.
//! Pages are never run. What is taken out is the video or the picture itself, read into a file the
//! library names, so nothing in the zip decides where anything is written.

use base64::Engine as _;
use glyphwall_core::config::{Paths, Plain};
use glyphwall_core::design::{self, Design, Spot};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

/// The largest script read into memory to look for a photo inside it.
const SCRIPT_LIMIT: u64 = 64 << 20;
/// The largest video or picture taken out.
const MEDIA_LIMIT: u64 = 2 << 30;

pub fn is_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// Whether the zip has a video, or the files of a web or Wallpaper Engine wallpaper.
pub fn holds_wallpaper(path: &Path) -> bool {
    let Ok(zip) = File::open(path).map_err(zip::result::ZipError::from).and_then(ZipArchive::new) else {
        return false;
    };
    let found = zip.file_names().any(|name| {
        let path = Path::new(name);
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        Plain::of(path) == Some(Plain::Video) || ["data.js", "wallpaper.js", "project.json"].contains(&file.as_ref())
    });
    found
}

/// A readable name from a download's file name: `aB3xY9kQ2p-red-car-live-wallpaper` is "Red car".
pub fn title(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let code = |w: &str| {
        w.len() >= 8 && w.chars().any(|c| c.is_ascii_digit()) && w.chars().any(|c| c.is_ascii_uppercase())
    };
    let words: Vec<&str> = stem
        .split(['-', '_', ' '])
        .enumerate()
        .filter(|(i, w)| !w.is_empty() && !(*i == 0 && code(w)))
        .map(|(_, w)| w)
        .filter(|w| !w.eq_ignore_ascii_case("live") && !w.eq_ignore_ascii_case("wallpaper"))
        .collect();
    let mut name = words.join(" ");
    if let Some(first) = name.get(..1) {
        name.replace_range(..1, &first.to_ascii_uppercase());
    }
    name
}

/// Writes the zip's wallpaper into the library and returns where. A video is preferred; then the
/// photo a web wallpaper carries in its script, which unlike the preview has no clock drawn on it;
/// then the largest picture.
pub fn unpack(file: &Path, name: &str, paths: &Paths) -> io::Result<PathBuf> {
    let mut zip = ZipArchive::new(File::open(file)?)?;
    let (mut video, mut picture): (Option<(u64, usize, String)>, Option<(u64, usize, String)>) = (None, None);
    let mut scripts = Vec::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let path = Path::new(entry.name());
        let extension = path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        let found = (entry.size(), i, extension);
        match Plain::of(path) {
            Some(Plain::Video) if video.as_ref().is_none_or(|v| v.0 < found.0) => video = Some(found),
            Some(Plain::Picture) if picture.as_ref().is_none_or(|p| p.0 < found.0) => picture = Some(found),
            _ if found.2 == "js" || found.2 == "html" => scripts.push(i),
            _ => {}
        }
    }
    let photo = if video.is_some() { None } else { embedded(&mut zip, &scripts)? };
    if let Some((bytes, extension)) = &photo {
        let clocked = mentions_clock(&mut zip, &scripts)?;
        return scene(paths, name, bytes, extension, clocked);
    }
    let Some((_, index, extension)) = video.or(picture) else {
        return Err(io::Error::other("The zip holds no video or picture that can be shown."));
    };
    std::fs::create_dir_all(paths.library())?;
    let output = paths.new_file(name, &extension);
    if let Err(e) = copy_entry(&mut zip, index, &output) {
        let _ = std::fs::remove_file(&output);
        return Err(e);
    }
    Ok(output)
}

/// A web wallpaper becomes a scene: its photo with our own effects in place of its scripts.
fn scene(paths: &Paths, name: &str, photo: &[u8], extension: &str, clock: bool) -> io::Result<PathBuf> {
    let image = design::new_image(paths, name, extension)?;
    std::fs::write(&image, photo)?;
    let mut design = Design::default().preset("Showroom");
    design.clock = if clock { Spot::TopLeft } else { Spot::Off };
    design::save(paths, name, &design, &image, None)
}

fn mentions_clock(zip: &mut ZipArchive<File>, scripts: &[usize]) -> io::Result<bool> {
    for &i in scripts {
        let mut text = Vec::new();
        zip.by_index(i)?.take(SCRIPT_LIMIT).read_to_end(&mut text)?;
        if String::from_utf8_lossy(&text).contains("clock") {
            return Ok(true);
        }
    }
    Ok(false)
}

fn copy_entry(zip: &mut ZipArchive<File>, index: usize, output: &Path) -> io::Result<()> {
    let entry = zip.by_index(index)?;
    let copied = io::copy(&mut entry.take(MEDIA_LIMIT + 1), &mut File::create(output)?)?;
    match copied > MEDIA_LIMIT {
        true => Err(io::Error::other("The wallpaper in the zip is too large.")),
        false => Ok(()),
    }
}

/// The largest picture written into a script as `data:image/...;base64,`.
fn embedded(zip: &mut ZipArchive<File>, scripts: &[usize]) -> io::Result<Option<(Vec<u8>, &'static str)>> {
    let mut best: Option<(Vec<u8>, &'static str)> = None;
    for &i in scripts {
        let entry = zip.by_index(i)?;
        let mut text = Vec::new();
        entry.take(SCRIPT_LIMIT).read_to_end(&mut text)?;
        let text = String::from_utf8_lossy(&text);
        for part in text.split("data:image/").skip(1) {
            let Some((kind, data)) = part.split_once(";base64,") else { continue };
            let extension = match kind {
                "jpeg" | "jpg" => "jpg",
                "png" => "png",
                _ => continue,
            };
            let end = data.find(|c: char| !(c.is_ascii_alphanumeric() || "+/=".contains(c)));
            let data = &data[..end.unwrap_or(data.len())];
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else { continue };
            // Small ones are icons and textures.
            if bytes.len() > 20_000 && best.as_ref().is_none_or(|b| b.0.len() < bytes.len()) {
                best = Some((bytes, extension));
            }
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, bytes) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn download_names_are_readable() {
        let name = |s: &str| title(Path::new(s));
        assert_eq!(name("G6Eq4w9LS7-black-porsche-coupe-live-wallpaper.zip"), "Black porsche coupe");
        assert_eq!(name("sunset_hills.zip"), "Sunset hills");
    }

    #[test]
    fn a_zip_gives_its_video_or_the_photo_in_its_script_and_writes_nowhere_else() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths { root: dir.path().join("home") };
        let zip = dir.path().join("a.zip");
        let photo = vec![7u8; 30_000];
        let script = format!("x={{photo:\"data:image/jpeg;base64,{}\"}}", base64::engine::general_purpose::STANDARD.encode(&photo));
        zip_of(&zip, &[("data.js", script.as_bytes()), ("preview.png", &[1; 50_000])]);
        let out = unpack(&zip, "Car", &paths).unwrap();
        assert_eq!(out, paths.library().join("Car.gscene"));
        let scene = Design::load(&out).unwrap();
        assert!(scene.parallax > 0.0 && scene.clock == Spot::Off);
        assert_eq!(std::fs::read(scene.image_path(&out)).unwrap(), photo);

        // A video wins, and its name in the zip has no say in where it goes.
        zip_of(&zip, &[("../../evil.mp4", b"movie"), ("preview.png", &[1; 50_000])]);
        let out = unpack(&zip, "Clip", &paths).unwrap();
        assert_eq!(out, paths.library().join("Clip.mp4"));
        assert!(!dir.path().join("evil.mp4").exists());

        zip_of(&zip, &[("notes.txt", b"nothing")]);
        assert!(unpack(&zip, "None", &paths).is_err());
    }
}
