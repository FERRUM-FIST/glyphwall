//! `glyphwall`: bakes media into `.gwall` and remote-controls the daemon.

mod convert;
mod daemon;
mod update;

use clap::{Parser, Subcommand};
use glyphwall_core::cache::Cache;
use glyphwall_core::mouse::Mouse;
use glyphwall_core::config::{color_text, parse_cell_px, parse_color, parse_effect_secs, parse_fps, parse_playlist_minutes, Config, Paths};
use glyphwall_core::{Effect, Reader, BUILTINS};
use glyphwall_win::desktop;
use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

#[derive(Parser)]
#[command(name = "glyphwall", version, about = "Low-overhead ASCII/glyph live wallpapers for Windows 11")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Open the GlyphWall window, optionally with a picture or video
    Open { file: Option<PathBuf> },
    /// Bake an image, animation or video into a .gwall wallpaper
    Convert(Box<convert::ConvertArgs>),
    /// Start the wallpaper daemon
    Run(daemon::RunArgs),
    /// Switch wallpaper: a built-in name or a .gwall file
    Set {
        wallpaper: String,
        /// Only on this screen: its number in `glyphwall status`, counted from the left
        #[arg(long)]
        screen: Option<String>,
        /// Only for a minute, unless `glyphwall keep` follows
        #[arg(long = "try")]
        on_approval: bool,
    },
    /// Keep the wallpaper being tried
    Keep,
    /// Go back from the wallpaper being tried
    Revert,
    /// Switch to the next wallpaper in the tray menu's order
    Next,
    /// Change the wallpaper by itself; without options, show the setting
    Playlist {
        /// Wallpapers that take turns: built-in names and files
        wallpapers: Vec<String>,
        /// Minutes between two changes; 0 = never
        #[arg(long, value_parser = playlist_minutes)]
        every: Option<u32>,
        #[arg(long, value_enum)]
        shuffle: Option<daemon::Switch>,
        /// Let every wallpaper take its turn again
        #[arg(long, conflicts_with = "wallpapers")]
        all: bool,
    },
    /// Rest while other programs are in front or can be heard
    Rest {
        /// Programs to rest behind, such as game.exe; they replace the list
        programs: Vec<String>,
        /// While another program plays sound
        #[arg(long, value_enum)]
        sound: Option<daemon::Switch>,
        /// Empty the list of programs
        #[arg(long, conflicts_with = "programs")]
        none: bool,
    },
    /// Change how one picture or video is played
    Tune {
        file: PathBuf,
        /// Percent of its own speed, 25 to 200
        #[arg(long, value_parser = clap::value_parser!(u16).range(25..=200))]
        speed: Option<u16>,
        /// Mirror it left to right
        #[arg(long, value_enum)]
        flip: Option<daemon::Switch>,
        /// Percent; 0 = silent
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=100))]
        volume: Option<u8>,
    },
    /// Freeze the wallpaper
    Pause,
    /// Continue after a pause
    Resume,
    /// Pause or resume
    Toggle,
    /// Change the frame rate cap: 10, 15, 24, 30 or 60
    Fps {
        #[arg(value_parser = fps)]
        cap: u32,
    },
    /// Change the cell size of the built-in wallpapers
    CellSize {
        /// Cell height in pixels at 100% scaling (8-64); the tray offers 10, 12, 16, 20 and 28
        #[arg(value_parser = cell_px)]
        px: u16,
    },
    /// Let the wallpaper break into characters and rebuild itself; without options, do it now
    Effect {
        /// off, mixed, scramble, fall, slide or burn
        #[arg(value_parser = effect)]
        kind: Option<Effect>,
        /// Seconds between two runs; 0 = only when the wallpaper changes
        #[arg(long, value_parser = effect_secs)]
        every: Option<u32>,
        /// auto or #rrggbb, for flames, streaks and loose letters
        #[arg(long, value_parser = color)]
        color: Option<Rgb>,
    },
    /// Choose what happens at the mouse pointer
    Mouse {
        /// all, spotlight, ripples, trail, scatter, depth or off
        #[arg(value_parser = mouse)]
        kind: Option<Mouse>,
        /// auto or #rrggbb
        #[arg(long, value_parser = color)]
        color: Option<Rgb>,
    },
    /// Start the daemon when you sign in to Windows; without on or off, show the setting
    Autostart {
        #[arg(value_enum)]
        switch: Option<daemon::Switch>,
        /// With on: start without a tray icon
        #[arg(long)]
        no_tray: bool,
    },
    /// Show state, frame rate and memory use of the running daemon
    Status {
        /// Refresh every second until interrupted
        #[arg(long)]
        watch: bool,
    },
    /// Make the daemon re-read config.ini
    Reload,
    /// Stop the daemon and restore the desktop
    Stop,
    /// List built-in wallpapers and the library
    List,
    /// Describe a .gwall file
    Info { file: PathBuf },
    /// Decode every frame of a .gwall file and check all checksums
    Verify { file: PathBuf },
    /// Inspect or shrink the conversion cache
    Cache {
        #[command(subcommand)]
        action: CacheAction,
        /// Cache directory (default: the cache folder in the GlyphWall data directory)
        #[arg(long, global = true)]
        cache_dir: Option<PathBuf>,
    },
    /// Install the newest release, as the daemon does once a day
    Update(update::UpdateArgs),
    /// Repaint the desktop, should anything ever be left behind
    Restore,
}

#[derive(Subcommand)]
enum CacheAction {
    /// Show entries, least recently used first
    List,
    /// Evict least recently used entries beyond the size cap
    Prune {
        /// Size cap in MB (default: cache_max_mb from config.ini)
        #[arg(long)]
        max_mb: Option<u64>,
    },
    /// Delete everything that is not in use
    Clear,
}

fn fps(s: &str) -> std::result::Result<u32, String> {
    parse_fps(s).ok_or_else(|| "choose 10, 15, 24, 30 or 60".into())
}

fn cell_px(s: &str) -> std::result::Result<u16, String> {
    parse_cell_px(s).ok_or_else(|| "choose 8 to 64".into())
}

fn effect(s: &str) -> std::result::Result<Effect, String> {
    Effect::parse(s).ok_or_else(|| "choose off, mixed, scramble, fall, slide or burn".into())
}

/// `auto` or a colour.
#[derive(Clone, Copy)]
struct Rgb(Option<u32>);

fn color(s: &str) -> std::result::Result<Rgb, String> {
    parse_color(s).map(Rgb).ok_or_else(|| "choose auto or #rrggbb".into())
}

fn mouse(s: &str) -> std::result::Result<Mouse, String> {
    Mouse::parse(s).ok_or_else(|| "choose all, spotlight, ripples, trail, scatter, depth or off".into())
}

fn playlist_minutes(s: &str) -> std::result::Result<u32, String> {
    parse_playlist_minutes(s).ok_or_else(|| "choose 0 to 10080 minutes".into())
}

fn effect_secs(s: &str) -> std::result::Result<u32, String> {
    parse_effect_secs(s).ok_or_else(|| "choose 0 to 86400".into())
}

fn main() -> ExitCode {
    // Coordinates must be physical pixels for the default canvas size to be right.
    glyphwall_win::monitors::enable_dpi_awareness();
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result {
    let paths = Paths::discover();
    match command {
        Command::Convert(args) => convert::run(*args, &paths),
        Command::Run(args) => daemon::start(&args),
        Command::Set { wallpaper, screen, on_approval } => {
            daemon::set(&wallpaper, screen.as_deref(), on_approval)
        }
        Command::Rest { programs, sound, none } => {
            if none {
                daemon::command("pause_apps none")?;
            } else if !programs.is_empty() {
                daemon::command(&format!("pause_apps {}", programs.join("|")))?;
            }
            if let Some(sound) = sound {
                let sound = if matches!(sound, daemon::Switch::On) { "on" } else { "off" };
                daemon::command(&format!("pause_sound {sound}"))?;
            }
            Ok(())
        }
        Command::Tune { file, speed, flip, volume } => daemon::tune(&paths, &file, speed, flip, volume),
        Command::Keep => daemon::command("keep").map(drop),
        Command::Revert => daemon::command("revert").map(drop),
        Command::Next => daemon::command("next").map(drop),
        Command::Playlist { wallpapers, every, shuffle, all } => {
            daemon::playlist(&paths, &wallpapers, every, shuffle, all)
        }
        Command::CellSize { px } => daemon::command(&format!("cell {px}")).map(drop),
        Command::Open { file } => daemon::open_window(file),
        Command::Effect { kind: None, every: None, color: None } => daemon::command("effect").map(drop),
        Command::Effect { kind, every, color } => {
            if let Some(Rgb(color)) = color {
                daemon::command(&format!("effect_color {}", color_text(color)))?;
            }
            if let Some(secs) = every {
                daemon::command(&format!("effect_secs {secs}"))?;
            }
            if let Some(kind) = kind {
                daemon::command(&format!("effect {}", kind.id()))?;
            }
            Ok(())
        }
        Command::Mouse { kind, color } => {
            if let Some(kind) = kind {
                daemon::command(&format!("mouse {}", kind.id()))?;
            }
            if let Some(Rgb(color)) = color {
                daemon::command(&format!("mouse_color {}", color_text(color)))?;
            }
            Ok(())
        }
        Command::Autostart { switch, no_tray } => daemon::autostart(switch, no_tray),
        Command::Pause => daemon::command("pause").map(drop),
        Command::Resume => daemon::command("resume").map(drop),
        Command::Toggle => daemon::command("toggle").map(drop),
        Command::Fps { cap } => daemon::command(&format!("fps {cap}")).map(drop),
        Command::Status { watch } => daemon::status(watch),
        Command::Reload => daemon::command("reload").map(drop),
        Command::Stop => daemon::stop(),
        Command::List => list(&paths),
        Command::Info { file } => info(&file),
        Command::Verify { file } => {
            let mut reader = Reader::open(&file)?;
            reader.verify()?;
            println!("{}: {} frames, all checksums match", file.display(), reader.header().frame_count);
            Ok(())
        }
        Command::Cache { action, cache_dir } => {
            let config = Config::load(&paths.config()).0;
            let dir = cache_dir.unwrap_or_else(|| paths.cache());
            manage_cache(action, dir, config.cache_max_mb)
        }
        Command::Update(args) => update::run(&args, &paths),
        Command::Restore => {
            desktop::restore();
            println!("Desktop repainted.");
            Ok(())
        }
    }
}

fn list(paths: &Paths) -> Result {
    println!("Built-in:");
    for (id, name) in BUILTINS {
        println!("  {id:<12} {name}");
    }
    println!("Library ({}):", paths.library().display());
    let files = paths.wallpapers();
    for f in &files {
        println!("  {}", f.display());
    }
    if files.is_empty() {
        println!("  (empty; add something with: glyphwall convert picture.png)");
    }
    Ok(())
}

fn info(file: &std::path::Path) -> Result {
    let reader = Reader::open(file)?;
    let h = reader.header();
    let keys = (0..h.frame_count)
        .filter(|f| reader.entry(*f).kind == glyphwall_core::FrameKind::Key)
        .count();
    let raw = h.cells() as u64 * h.color.planes() as u64 * h.frame_count as u64;
    let size = std::fs::metadata(file)?.len();
    println!("grid:        {} x {} cells of {} x {} px", h.cols, h.rows, h.cell_w, h.cell_h);
    println!("color:       {:?}, ink #{:06x} on #{:06x}", h.color, h.tint, h.background);
    println!("glyphs:      {}", reader.glyphs().len());
    println!("frames:      {} ({keys} keyframes)", h.frame_count);
    if h.frame_count > 1 {
        let secs = reader.total_duration_us() as f64 / 1e6;
        let mode = if h.looping { "looping" } else { "plays once" };
        println!("duration:    {secs:.2} s, {mode}");
    } else {
        println!("duration:    static (rendered once, then the daemon sleeps)");
    }
    println!("size:        {:.1} KB ({:.1}x smaller than raw cells)", size as f64 / 1024.0, raw as f64 / size as f64);
    println!("largest:     {:.1} KB per frame", h.max_frame_len as f64 / 1024.0);
    println!("access:      {}", if reader.is_mapped() { "memory-mapped" } else { "streamed in chunks" });
    Ok(())
}

fn manage_cache(action: CacheAction, dir: PathBuf, default_mb: u64) -> Result {
    let mb = |bytes: u64| bytes as f64 / (1 << 20) as f64;
    let cap = match action {
        CacheAction::Prune { max_mb: Some(v) } => v,
        _ => default_mb,
    };
    let cache = Cache::open(dir, cap.saturating_mul(1 << 20))?;
    match action {
        CacheAction::List => {
            let entries = cache.entries()?;
            for e in &entries {
                let age = e.last_used.elapsed().unwrap_or_default().as_secs();
                let name = e.path.file_name().unwrap_or_default().to_string_lossy();
                println!("{:>9.2} MB  used {:>4}h{:02}m ago  {name}", mb(e.bytes), age / 3600, age / 60 % 60);
            }
            let total = entries.iter().map(|e| e.bytes).sum();
            println!("{} entries, {:.2} of {cap} MB in {}", entries.len(), mb(total), cache.dir().display());
        }
        CacheAction::Prune { .. } | CacheAction::Clear => {
            let evicted = match action {
                CacheAction::Clear => cache.clear()?,
                _ => cache.evict(None)?,
            };
            println!("Removed {} entries ({:.2} MB)", evicted.files, mb(evicted.bytes));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn command_line_is_consistent() {
        Cli::command().debug_assert();
    }
}
