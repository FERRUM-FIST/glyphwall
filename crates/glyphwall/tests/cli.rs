//! Drives the real `glyphwall.exe` end to end in a throwaway data directory.

use glyphwall_core::{glyphs, ColorMode, Player, Reader};
use image::{Delay, Frame, Rgb, RgbImage, Rgba, RgbaImage};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_glyphwall"))
            .env("GLYPHWALL_HOME", self.0.path().join("home"))
            .current_dir(self.0.path())
            .args(args)
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    fn fails(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(!out.status.success(), "{args:?} should fail");
        String::from_utf8(out.stderr).unwrap()
    }

    /// Left half black, right half the given colour.
    fn picture(&self, name: &str, color: [u8; 3]) -> PathBuf {
        let path = self.path(name);
        RgbImage::from_fn(320, 180, |x, _| Rgb(if x < 160 { [0; 3] } else { color })).save(&path).unwrap();
        path
    }

    fn cached(&self) -> usize {
        std::fs::read_dir(self.path("home/cache")).map_or(0, |d| d.count())
    }
}

fn first_frame(path: &Path) -> Player {
    let mut player = Player::new(Reader::open(path).unwrap());
    player.advance(Duration::ZERO).unwrap();
    player
}

#[test]
fn converts_every_still_format_into_the_library() {
    let home = Home::new();
    for name in ["a.png", "b.jpg", "c.webp"] {
        home.picture(name, [255; 3]);
        home.ok(&["convert", name, "--canvas", "320x180"]);
        let stem = name.split('.').next().unwrap();
        let player = first_frame(&home.path(&format!("home/library/{stem}.gwall")));
        assert!(player.is_static());
        let h = player.header();
        assert_eq!((h.cols, h.rows, h.color, h.background), (40, 12, ColorMode::Mono, 0));
        let slots: Vec<u32> = player.words()[..40].iter().map(|w| w & glyphs::SLOT_MASK).collect();
        assert_eq!(slots[2], glyphs::slot(' ').unwrap() as u32, "{name}: black is blank");
        let dense = "MWQBNR".chars().any(|c| glyphs::slot(c).unwrap() as u32 == slots[37]);
        assert!(dense, "{name}: white is one of the densest letters, not slot {}", slots[37]);
    }
    let listing = home.ok(&["list"]);
    assert!(listing.contains("starfield") && listing.contains("b.gwall"));
}

#[test]
fn colour_modes_charsets_and_cell_sizes() {
    let home = Home::new();
    home.picture("p.png", [255, 0, 0]);
    let convert = |extra: &[&str]| {
        let mut args = vec!["convert", "p.png", "--canvas", "320x180", "-o", "out.gwall"];
        args.extend(extra);
        home.ok(&args);
        first_frame(&home.path("out.gwall"))
    };
    let p = convert(&["--color", "full", "--charset", "blocks", "--cell", "10x20"]);
    assert_eq!((p.header().cols, p.header().rows), (32, 9));
    assert_eq!(p.words()[31] >> 16, 0xf800, "pure red in RGB565");
    // Still open, so it must not be replaced behind the reader's back.
    assert!(home.fails(&["convert", "p.png", "-o", "out.gwall"]).contains("out.gwall"));
    drop(p);

    let p = convert(&["--color", "tinted", "--tint", "#00ff41", "--charset", "braille"]);
    assert_eq!((p.header().color, p.header().tint), (ColorMode::Tinted, 0x00ff41));
    drop(p);

    let p = convert(&["--ramp", " ab", "--invert"]);
    assert_eq!(p.words()[0] & glyphs::SLOT_MASK, glyphs::slot('b').unwrap() as u32);

    assert!(home.fails(&["convert", "p.png", "--ramp", "é"]).contains("atlas"));
    assert!(home.fails(&["convert", "p.png", "--cell", "0x4"]).contains("WIDTHxHEIGHT"));
    assert!(home.fails(&["convert", "missing.png"]).contains("does not exist"));
}

#[test]
fn animated_gif_keeps_its_timing() {
    let home = Home::new();
    let mut encoder =
        image::codecs::gif::GifEncoder::new(std::fs::File::create(home.path("a.gif")).unwrap());
    encoder.set_repeat(image::codecs::gif::Repeat::Infinite).unwrap();
    for (level, ms) in [(0u8, 200), (255, 400), (120, 200)] {
        let image = RgbaImage::from_pixel(64, 64, Rgba([level, level, level, 255]));
        let delay = Delay::from_numer_denom_ms(ms, 1);
        encoder.encode_frame(Frame::from_parts(image, 0, 0, delay)).unwrap();
    }
    drop(encoder);
    home.ok(&["convert", "a.gif", "-o", "a.gwall", "--fps", "10"]);
    let reader = Reader::open(&home.path("a.gwall")).unwrap();
    let durations: Vec<u32> = (0..3).map(|i| reader.entry(i).duration_us).collect();
    assert_eq!((reader.header().frame_count, durations), (3, vec![200_000, 400_000, 200_000]));
    assert!(home.ok(&["info", "a.gwall"]).contains("looping"));
    assert!(home.ok(&["verify", "a.gwall"]).contains("3 frames"));

    home.ok(&["convert", "a.gif", "-o", "cut.gwall", "--fps", "10", "--start", "0.3", "--duration", "0.4"]);
    let cut = Reader::open(&home.path("cut.gwall")).unwrap();
    assert_eq!((cut.header().frame_count, cut.total_duration_us()), (2, 400_000));
}

#[test]
fn bad_wishes_are_refused_before_anything_starts() {
    let home = Home::new();
    assert!(home.fails(&["effect", "explode"]).contains("scramble"));
    assert!(home.fails(&["effect", "--every", "-1"]).contains("--every") || !home.path("home").exists());
    assert!(home.fails(&["open", "missing.png"]).contains("does not exist"));
}

#[test]
fn cache_hits_and_lru_eviction() {
    let home = Home::new();
    // Noise, so each bake is large enough to push another one out of a 0 MB cache.
    home.picture("a.png", [255; 3]);
    home.picture("b.png", [200; 3]);
    assert!(!home.ok(&["convert", "a.png"]).contains("from cache"));
    assert!(home.ok(&["convert", "a.png"]).contains("from cache"));
    assert!(!home.ok(&["convert", "a.png", "--invert"]).contains("from cache"));
    assert_eq!(home.cached(), 2);
    let out = home.ok(&["convert", "b.png", "--cache-max-mb", "0"]);
    assert!(out.contains("2 old cache entries evicted"), "{out}");
    assert_eq!(home.cached(), 1, "the newest entry always survives");
    assert!(home.ok(&["cache", "list"]).contains("1 entries"));
    assert!(home.ok(&["cache", "clear"]).contains("Removed 1"));

    home.ok(&["convert", "b.png", "--no-cache"]);
    assert_eq!(home.cached(), 0);
    home.ok(&["convert", "b.png", "--cache-dir", "elsewhere"]);
    assert_eq!((home.cached(), std::fs::read_dir(home.path("elsewhere")).unwrap().count()), (0, 1));
}

#[test]
fn damaged_files_are_reported() {
    let home = Home::new();
    home.picture("a.png", [255; 3]);
    home.ok(&["convert", "a.png", "-o", "a.gwall"]);
    let mut bytes = std::fs::read(home.path("a.gwall")).unwrap();
    let middle = 80 + 40 + 6;
    bytes[middle] ^= 1;
    std::fs::write(home.path("a.gwall"), bytes).unwrap();
    assert!(home.fails(&["verify", "a.gwall"]).contains("checksum"));
    assert!(home.fails(&["info", "a.png"]).contains("not a .gwall file"));
    std::fs::write(home.path("junk.bin"), b"neither picture nor video").unwrap();
    home.fails(&["convert", "junk.bin"]);
    assert!(!home.path("home/library/junk.gwall").exists());
}

/// Speaks FFmpeg's side of the pipe: checks the arguments, then emits ten raw frames whose
/// brightness flips halfway.
const FAKE_FFMPEG: &str = r#"
use std::io::Write;
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let after = |flag: &str| args[args.iter().position(|a| a == flag).expect(flag) + 1].clone();
    assert!(std::path::Path::new(&after("-i")).is_absolute());
    assert_eq!((after("-f").as_str(), after("-pix_fmt").as_str()), ("rawvideo", "rgb24"));
    if after("-i").contains("broken") {
        eprintln!("moov atom not found");
        std::process::exit(1);
    }
    let vf = after("-vf");
    let mut size = vf.split("scale=").nth(1).unwrap().split(':').map(|n| n.parse::<usize>());
    let (w, h) = (size.next().unwrap().unwrap(), size.next().unwrap().unwrap());
    let mut out = std::io::stdout().lock();
    for i in 0..10 {
        out.write_all(&vec![if i < 5 { 0u8 } else { 255 }; w * h * 3]).unwrap();
    }
}
"#;

#[test]
fn the_ffmpeg_pipe_is_decoded_and_errors_are_relayed() {
    let home = Home::new();
    std::fs::write(home.path("fake.rs"), FAKE_FFMPEG).unwrap();
    let exe = home.path("ffmpeg.exe");
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let built = Command::new(rustc).arg(home.path("fake.rs")).arg("-o").arg(&exe).status().unwrap();
    assert!(built.success());
    let convert = |input: &str| {
        std::fs::write(home.path(input), b"not a picture").unwrap();
        Command::new(env!("CARGO_BIN_EXE_glyphwall"))
            .env("GLYPHWALL_HOME", home.path("home"))
            .env("GLYPHWALL_FFMPEG", &exe)
            .current_dir(home.0.path())
            .args(["convert", input, "-o", "v.gwall", "--fps", "10", "--decoder", "ffmpeg"])
            .output()
            .unwrap()
    };
    let out = convert("movie.mkv");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let reader = Reader::open(&home.path("v.gwall")).unwrap();
    assert_eq!((reader.header().frame_count, reader.total_duration_us()), (2, 1_000_000));

    let out = convert("broken.mkv");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("moov atom not found"));
}
