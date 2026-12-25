//! Talking to, starting and stopping `glyphwalld`.

use crate::Result;
use clap::{Args, ValueEnum};
use glyphwall_core::config::{playlist_text, Config, Paths, Wallpaper};
use glyphwall_win::autostart::Autostart;
use glyphwall_win::{ipc, process};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(5);
const DETACHED_PROCESS: u32 = 0x8;

#[derive(Clone, Copy, ValueEnum)]
pub enum Switch {
    On,
    Off,
}

#[derive(Args)]
pub struct RunArgs {
    /// Built-in name or .gwall file to start with
    #[arg(long)]
    wallpaper: Option<String>,
    /// Frame rate cap: 10, 15, 24, 30 or 60
    #[arg(long, value_parser = crate::fps)]
    fps: Option<u32>,
    /// Low-memory mode without a tray icon; control it with this command line instead
    #[arg(long)]
    no_tray: bool,
    /// Do not start the small helper process that restores the desktop after a crash
    #[arg(long)]
    no_guard: bool,
}

/// Sends a command. Fails if no daemon runs or it reports an error.
pub fn command(text: &str) -> Result<String> {
    let answer = ipc::request(text, TIMEOUT)?
        .ok_or("the GlyphWall daemon is not running (start it with: glyphwall run)")?;
    match answer.strip_prefix("error: ") {
        Some(e) => Err(e.to_owned().into()),
        None => Ok(answer),
    }
}

pub fn is_running() -> bool {
    ipc::daemon_window().is_some()
}

/// Relative paths mean nothing to a process with another working directory.
pub fn resolve(wallpaper: &str) -> Result<Wallpaper> {
    Ok(match Wallpaper::parse(wallpaper) {
        Wallpaper::File(path) => {
            let path: PathBuf = std::path::absolute(path)?;
            if !path.is_file() {
                return Err(format!("{wallpaper:?} is neither a built-in wallpaper nor a file").into());
            }
            Wallpaper::File(path)
        }
        builtin => builtin,
    })
}

pub fn set(wallpaper: &str, screen: Option<&str>, on_approval: bool) -> Result {
    let wallpaper = resolve(wallpaper)?;
    let verb = if on_approval { "try" } else { "set" };
    let text = match screen {
        Some(screen) => format!("{verb}_on {screen} {wallpaper}"),
        None => format!("{verb} {wallpaper}"),
    };
    command(&text).map(drop)
}

fn sibling(name: &str) -> Result<PathBuf> {
    let exe = std::env::current_exe()?.with_file_name(name);
    if !exe.is_file() {
        return Err(format!("{} is missing", exe.display()).into());
    }
    Ok(exe)
}

fn daemon_exe() -> Result<PathBuf> {
    sibling("glyphwalld.exe")
}

pub fn open_window(file: Option<PathBuf>) -> Result {
    // Checked here, because the window could only complain in a box of its own.
    if let Some(file) = file.as_ref().filter(|f| !f.is_file()) {
        return Err(format!("{} does not exist", file.display()).into());
    }
    process::keep_streams();
    Command::new(sibling("glyphwall-ui.exe")?).args(file).creation_flags(DETACHED_PROCESS).spawn()?;
    Ok(())
}

pub fn autostart(switch: Option<Switch>, no_tray: bool) -> Result {
    if no_tray && !matches!(switch, Some(Switch::On)) {
        return Err("--no-tray only goes with: glyphwall autostart on".into());
    }
    let auto = Autostart::default();
    // Switching off must work even if the daemon has been moved or deleted.
    if let Some(Switch::Off) = switch {
        auto.disable()?;
        println!("Start with Windows: off");
        return Ok(());
    }
    let exe = daemon_exe()?;
    if let Some(Switch::On) = switch {
        auto.enable(&exe, if no_tray { &["--no-tray"] } else { &[] })?;
    }
    println!("Start with Windows: {}", if auto.is_enabled(&exe) { "on" } else { "off" });
    Ok(())
}

pub fn start(args: &RunArgs) -> Result {
    let wallpaper = args.wallpaper.as_deref().map(resolve).transpose()?;
    if is_running() {
        if let Some(w) = wallpaper {
            command(&format!("set {w}"))?;
        }
        if let Some(fps) = args.fps {
            command(&format!("fps {fps}"))?;
        }
        println!("GlyphWall is already running.");
        return Ok(());
    }
    let exe = daemon_exe()?;
    let mut daemon = Command::new(&exe);
    if let Some(w) = wallpaper {
        daemon.arg("--wallpaper").arg(w.to_string());
    }
    if let Some(fps) = args.fps {
        daemon.args(["--fps", &fps.to_string()]);
    }
    if args.no_tray {
        daemon.arg("--no-tray");
    }
    if args.no_guard {
        daemon.arg("--no-guard");
    }
    process::keep_streams();
    let mut child = daemon
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS)
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !is_running() {
        if let Some(status) = child.try_wait()? {
            return Err(format!("the daemon exited during startup ({status}); see glyphwalld.log").into());
        }
        if Instant::now() > deadline {
            return Err("the daemon did not come up within 10 seconds".into());
        }
        sleep(Duration::from_millis(50));
    }
    println!("GlyphWall is running (pid {}).", child.id());
    Ok(())
}

pub fn status(watch: bool) -> Result {
    loop {
        println!("{}", command("status")?);
        if !watch {
            return Ok(());
        }
        println!();
        sleep(Duration::from_secs(1));
    }
}

pub fn stop() -> Result {
    stop_quietly()?;
    println!("GlyphWall stopped; desktop restored.");
    Ok(())
}

pub fn stop_quietly() -> Result {
    command("stop")?;
    let deadline = Instant::now() + TIMEOUT;
    while is_running() {
        if Instant::now() > deadline {
            return Err("the daemon is still shutting down".into());
        }
        sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// Changes what was given; with nothing given, says how the playlist stands.
pub fn playlist(paths: &Paths, names: &[String], every: Option<u32>, shuffle: Option<Switch>, all: bool) -> Result {
    let list = names.iter().map(|name| resolve(name)).collect::<Result<Vec<_>>>()?;
    if all {
        command("playlist all")?;
    } else if !list.is_empty() {
        command(&format!("playlist {}", playlist_text(&list)))?;
    }
    if let Some(shuffle) = shuffle {
        command(&format!("playlist_shuffle {}", if matches!(shuffle, Switch::On) { "on" } else { "off" }))?;
    }
    if let Some(minutes) = every {
        command(&format!("playlist_every {minutes}"))?;
    }
    if list.is_empty() && every.is_none() && shuffle.is_none() && !all {
        let (config, _) = Config::load(&paths.config());
        match config.playlist_minutes {
            0 => println!("Changes by itself: never"),
            minutes => println!("Changes by itself: every {minutes} minutes"),
        }
        println!("Shuffle: {}", if config.playlist_shuffle { "on" } else { "off" });
        if config.playlist.is_empty() {
            println!("Takes turns: every wallpaper");
        }
        for wallpaper in &config.playlist {
            println!("Takes turns: {}", wallpaper.name());
        }
    }
    Ok(())
}

/// Changes what was given about one file, and says how it is played now.
pub fn tune(paths: &Paths, file: &Path, speed: Option<u16>, flip: Option<Switch>, volume: Option<u8>) -> Result {
    let file = std::path::absolute(file)?;
    if !file.is_file() {
        return Err(format!("{} does not exist", file.display()).into());
    }
    let path = paths.config();
    let (mut config, _) = Config::load(&path);
    let mut tune = config.tune(&file);
    tune.speed = speed.unwrap_or(tune.speed);
    tune.flip = flip.map_or(tune.flip, |f| matches!(f, Switch::On));
    tune.volume = volume.unwrap_or(tune.volume);
    config.set_tune(&file, tune);
    config.save(&path)?;
    if is_running() {
        command("reload")?;
    }
    let flip = if tune.flip { "on" } else { "off" };
    println!("speed {}%, mirrored {flip}, volume {}%", tune.speed, tune.volume);
    Ok(())
}
