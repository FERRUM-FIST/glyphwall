//! `glyphwall convert`.

use crate::{daemon, Result};
use clap::{Args, ValueEnum};
use glyphwall_convert::{bake, bake_cached, Charset, Decoder, Fit, Options};
use glyphwall_core::cache::Cache;
use glyphwall_core::config::{Config, Paths};
use glyphwall_core::format::parse_rgb;
use glyphwall_core::{ColorMode, Reader};
use glyphwall_win::monitors;
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Clone, Copy, ValueEnum)]
enum CharsetArg {
    /// The characters ASCII art is traditionally set in, chosen by brightness and outline
    Typeset,
    /// A-Z and a-z, chosen to follow the outlines in the picture
    Letters,
    /// All 94 visible ASCII characters, chosen the same way
    Full,
    /// ASCII punctuation, chosen the same way
    Symbols,
    /// Ten-step ASCII ramp
    Ascii,
    /// Long ASCII ramp with finer tones
    Dense,
    /// Shade blocks
    Blocks,
    /// 2x4 dots per cell, the sharpest option
    Braille,
}

#[derive(Clone, Copy, ValueEnum)]
enum ColorArg {
    /// One ink on true black; best for OLED
    Mono,
    /// One hue in 256 brightness levels
    Tinted,
    /// 65536 colours per cell
    Full,
}

#[derive(Clone, Copy, ValueEnum)]
enum FitArg {
    Cover,
    Contain,
    Stretch,
}

#[derive(Clone, Copy, ValueEnum)]
enum DecoderArg {
    /// ffmpeg if installed, otherwise the codecs built into Windows
    Auto,
    /// Windows Media Foundation, on the graphics card if it can
    Windows,
    /// The same on the processor alone
    Software,
    /// An external ffmpeg.exe (PATH or GLYPHWALL_FFMPEG)
    Ffmpeg,
}

#[derive(Args)]
pub struct ConvertArgs {
    /// PNG, JPG, WEBP, GIF or BMP picture, or a video file
    input: PathBuf,
    /// Output file (default: <input name>.gwall in the library, where the tray menu finds it)
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Switch the running daemon to the result
    #[arg(long)]
    apply: bool,

    /// Screen size to lay the grid out for (default: the primary monitor)
    #[arg(long, value_name = "WxH", value_parser = size)]
    canvas: Option<(u32, u32)>,
    /// Cell size in pixels
    #[arg(long, value_name = "WxH", default_value = "8x16", value_parser = size)]
    cell: (u32, u32),
    #[arg(long, value_enum, default_value = "typeset")]
    charset: CharsetArg,
    /// Use only these ASCII characters, in any order, for example your name; replaces --charset
    #[arg(long, value_name = "CHARS", conflicts_with = "ramp")]
    letters: Option<String>,
    /// How closely letters follow outlines, 0 to 1; for typeset, letters, full and symbols
    #[arg(long, default_value_t = 0.6)]
    edges: f32,
    /// Custom characters from dark to bright; replaces --charset
    #[arg(long, value_name = "CHARS")]
    ramp: Option<String>,
    #[arg(long, value_enum, default_value = "mono")]
    color: ColorArg,
    /// Ink colour for mono and tinted
    #[arg(long, value_name = "#RRGGBB", default_value = "#ffffff", value_parser = rgb)]
    tint: u32,
    #[arg(long, value_name = "#RRGGBB", default_value = "#000000", value_parser = rgb)]
    background: u32,
    /// Light that spills from the characters into the space around them, 0 to 1
    #[arg(long, default_value_t = 0.75)]
    glow: f32,
    #[arg(long, value_enum, default_value = "cover")]
    fit: FitArg,
    /// Above 1 darkens mid-tones, below 1 brightens them
    #[arg(long, default_value_t = 1.0)]
    gamma: f32,
    #[arg(long, default_value_t = 1.0)]
    contrast: f32,
    /// 0 turns the picture grey, above 1 makes its colours vivid
    #[arg(long, default_value_t = 1.0)]
    saturation: f32,
    /// Swap dark and bright
    #[arg(long)]
    invert: bool,

    /// Frame rate for animations and video (1-120)
    #[arg(long, default_value_t = 15)]
    fps: u32,
    /// Skip this many seconds of the input
    #[arg(long, value_name = "SECONDS", default_value_t = 0.0)]
    start: f64,
    /// Convert at most this many seconds
    #[arg(long, value_name = "SECONDS")]
    duration: Option<f64>,
    /// Ignore changes between frames smaller than this (0-255)
    #[arg(long, default_value_t = 6)]
    stability: u8,
    /// Frames between keyframes
    #[arg(long, default_value_t = 120)]
    keyframe_interval: u16,
    /// Stop on the last frame instead of looping
    #[arg(long)]
    once: bool,
    #[arg(long, value_enum, default_value = "auto")]
    decoder: DecoderArg,

    /// Where finished conversions are cached
    #[arg(long)]
    cache_dir: Option<PathBuf>,
    /// Cache size cap; least recently used entries go first (default: cache_max_mb from config.ini)
    #[arg(long, value_name = "MB")]
    cache_max_mb: Option<u64>,
    /// Neither read nor write the cache
    #[arg(long)]
    no_cache: bool,
}

fn size(s: &str) -> std::result::Result<(u32, u32), String> {
    s.split_once(['x', 'X'])
        .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)))
        .filter(|(w, h)| *w > 0 && *h > 0)
        .ok_or_else(|| "expected WIDTHxHEIGHT, for example 8x16".into())
}

fn rgb(s: &str) -> std::result::Result<u32, String> {
    parse_rgb(s).ok_or_else(|| "expected a colour like #00ff41".into())
}

impl ConvertArgs {
    fn options(&self) -> Result<Options> {
        let cell = |v: u32| {
            u16::try_from(v).ok().filter(|v| *v <= 256).ok_or("cells can be at most 256 pixels")
        };
        Ok(Options {
            canvas: self.canvas.unwrap_or_else(primary_monitor),
            cell: (cell(self.cell.0)?, cell(self.cell.1)?),
            charset: match (&self.ramp, &self.letters, self.charset) {
                (Some(ramp), ..) => Charset::Custom(ramp.clone()),
                (_, Some(letters), _) => Charset::Match(letters.clone()),
                (.., CharsetArg::Typeset) => Charset::typeset(),
                (.., CharsetArg::Letters) => Charset::letters(),
                (.., CharsetArg::Full) => Charset::full_ascii(),
                (.., CharsetArg::Symbols) => Charset::symbols(),
                (.., CharsetArg::Ascii) => Charset::Ascii,
                (.., CharsetArg::Dense) => Charset::Dense,
                (.., CharsetArg::Blocks) => Charset::Blocks,
                (.., CharsetArg::Braille) => Charset::Braille,
            },
            color: match self.color {
                ColorArg::Mono => ColorMode::Mono,
                ColorArg::Tinted => ColorMode::Tinted,
                ColorArg::Full => ColorMode::Full,
            },
            tint: self.tint,
            background: self.background,
            glow: self.glow,
            fit: match self.fit {
                FitArg::Cover => Fit::Cover,
                FitArg::Contain => Fit::Contain,
                FitArg::Stretch => Fit::Stretch,
            },
            gamma: self.gamma,
            contrast: self.contrast,
            invert: self.invert,
            saturation: self.saturation,
            edges: self.edges,
            fps: self.fps,
            start_secs: self.start,
            max_secs: self.duration,
            stability: self.stability,
            keyframe_interval: self.keyframe_interval,
            looping: !self.once,
            decoder: match self.decoder {
                DecoderArg::Auto => Decoder::Auto,
                DecoderArg::Windows => Decoder::MediaFoundation,
                DecoderArg::Software => Decoder::Software,
                DecoderArg::Ffmpeg => Decoder::Ffmpeg,
            },
        })
    }
}

fn primary_monitor() -> (u32, u32) {
    let all = monitors::all();
    let primary = all.iter().find(|m| (m.rect.left, m.rect.top) == (0, 0)).or(all.first());
    primary.map_or((1920, 1080), |m| (m.rect.width() as u32, m.rect.height() as u32))
}

pub fn run(args: ConvertArgs, paths: &Paths) -> Result {
    if !args.input.is_file() {
        return Err(format!("{} does not exist", args.input.display()).into());
    }
    let options = args.options()?;
    let output = match &args.output {
        Some(path) => std::path::absolute(path)?,
        // Never over an earlier wallpaper of the same name.
        None => paths.new_wallpaper(&args.input.file_stem().unwrap_or_default().to_string_lossy()),
    };
    if output == std::path::absolute(&args.input)? {
        return Err("the output would overwrite the input".into());
    }
    if let Some(dir) = output.parent() {
        fs::create_dir_all(dir)?;
    }

    let started = Instant::now();
    let live = std::io::stderr().is_terminal();
    let mut progress = |frames: u64| {
        if live && frames % 25 == 0 {
            eprint!("\r{frames} frames");
            let _ = std::io::stderr().flush();
        }
    };
    let mut note = String::new();
    if args.no_cache {
        let playing = release(&output);
        bake(&args.input, &output, &options, &mut progress)?;
        reapply(playing, &output)?;
    } else {
        let config = Config::load(&paths.config()).0;
        let cap = args.cache_max_mb.unwrap_or(config.cache_max_mb).saturating_mul(1 << 20);
        let dir = args.cache_dir.clone().unwrap_or_else(|| paths.cache());
        let cache = Cache::open(dir, cap)?;
        let baked = bake_cached(&args.input, &options, &cache, &mut progress)?;
        if baked.hit {
            note.push_str(", from cache");
        }
        if baked.evicted.files > 0 {
            note.push_str(&format!(", {} old cache entries evicted", baked.evicted.files));
        }
        let playing = release(&output);
        copy(&baked.path, &output)?;
        reapply(playing, &output)?;
    }
    if live {
        eprint!("\r");
    }

    let reader = Reader::open(&output)?;
    let h = reader.header();
    println!(
        "{}: {}x{} cells, {} frame{}, {:.1} KB in {:.1} s{note}",
        output.display(),
        h.cols,
        h.rows,
        h.frame_count,
        if h.frame_count == 1 { "" } else { "s" },
        fs::metadata(&output)?.len() as f64 / 1024.0,
        started.elapsed().as_secs_f32(),
    );
    if args.apply {
        daemon::command(&format!("set {}", output.display()))?;
    }
    Ok(())
}

/// Asks the daemon to let go of `output` if that is what it is playing, so it can be replaced.
fn release(output: &Path) -> bool {
    let current = format!("wallpaper: {}", output.display());
    let playing = output.is_file()
        && daemon::is_running()
        && daemon::command("status").is_ok_and(|s| s.lines().any(|l| l == current));
    playing && daemon::command(&format!("unload {}", output.display())).is_ok()
}

fn reapply(playing: bool, output: &Path) -> Result {
    if playing {
        daemon::command(&format!("reopen {}", output.display()))?;
    }
    Ok(())
}

/// Puts a finished conversion in place through a temporary name, so the destination is always
/// either old or complete. On the same drive both names share one copy of the data; nothing ever
/// writes into a finished file, so that is safe.
fn copy(from: &Path, to: &Path) -> Result {
    let mut temp = to.as_os_str().to_owned();
    temp.push(format!(".{}.tmp", std::process::id()));
    let temp = PathBuf::from(temp);
    let result = fs::hard_link(from, &temp)
        .or_else(|_| fs::copy(from, &temp).map(drop))
        .and_then(|_| fs::rename(&temp, to));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|e| format!("could not write {}: {e}", to.display()).into())
}
