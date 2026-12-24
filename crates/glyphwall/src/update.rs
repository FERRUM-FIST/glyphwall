//! `glyphwall update`: fetches a newer release and swaps the programs for it. Windows' own `curl`
//! and `tar` do the fetching and unpacking. A running program can be renamed though not overwritten,
//! so the old ones step aside and are deleted the next time round.

use crate::{daemon, Result};
use glyphwall_core::config::Paths;
use glyphwall_core::update::{updatable, Manifest, MARKER, PROGRAMS};
use glyphwall_win::process::{self, SingleInstance};
use glyphwall_win::{installed, tray};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

const SOURCE: &str = "https://github.com/FERRUM-FIST/glyphwall/releases/latest/download";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// No console window for the helpers when the daemon starts an update.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;

#[derive(clap::Args)]
pub struct UpdateArgs {
    /// Only tell whether there is a newer release
    #[arg(long)]
    check: bool,
    /// Report the outcome in a message box, for the tray menu
    #[arg(long, hide = true)]
    say: bool,
    #[arg(long, hide = true, default_value = SOURCE)]
    from: String,
}

pub fn run(args: &UpdateArgs, paths: &Paths) -> Result {
    let outcome = update(args);
    let (text, failed) = match &outcome {
        Ok(text) => (text.clone(), false),
        Err(e) => (format!("The update did not work: {e}"), true),
    };
    let _ = fs::create_dir_all(&paths.root);
    let _ = fs::write(paths.root.join("update.log"), format!("{text}\n"));
    if args.say {
        tray::show_message("GlyphWall", &text, failed);
    }
    println!("{text}");
    outcome.map(drop)
}

fn update(args: &UpdateArgs) -> Result<String> {
    let exe = env::current_exe()?;
    let folder = exe.parent().ok_or("the program has no folder")?;
    if !updatable(folder) {
        return Ok("This copy was built from source, so it is left as it is.".into());
    }
    let Some(_only_one) = SingleInstance::acquire("GlyphWallUpdate") else {
        return Ok("An update is already under way.".into());
    };
    for name in PROGRAMS {
        let _ = fs::remove_file(folder.join(format!("{name}.old")));
    }
    let manifest = fetch(&format!("{}/latest.txt", args.from))?;
    let manifest = Manifest::parse(&String::from_utf8_lossy(&manifest)).ok_or("the release notice is damaged")?;
    if !manifest.is_newer_than(CURRENT) {
        return Ok(format!("GlyphWall {CURRENT} is the newest version."));
    }
    if args.check {
        return Ok(format!("GlyphWall {} is available; this is {CURRENT}.", manifest.version));
    }

    let work = folder.join("update");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work)?;
    let done = install(args, &manifest, folder, &work);
    let _ = fs::remove_dir_all(&work);
    done?;
    // "Installed apps" shows the version that is really there now.
    if installed::text(installed::UNINSTALL_KEY, "InstallLocation").is_some_and(|at| Path::new(&at) == folder) {
        installed::set_text(installed::UNINSTALL_KEY, "DisplayVersion", &manifest.version)?;
    }
    restart(folder)?;
    Ok(format!("GlyphWall was updated to {}.", manifest.version))
}

fn install(args: &UpdateArgs, manifest: &Manifest, folder: &Path, work: &Path) -> Result {
    let package = manifest.package();
    let bytes = fetch(&format!("{}/{package}.zip", args.from))?;
    if process::sha256(&bytes)? != manifest.sha256 {
        return Err("the download does not match its checksum".into());
    }
    let archive = work.join("package.zip");
    fs::write(&archive, bytes)?;
    let unpacked = system("tar.exe")?
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(work)
        .stdin(Stdio::null())
        .status()?;
    if !unpacked.success() {
        return Err("the package could not be unpacked".into());
    }
    let fresh = work.join(package);
    if let Some(missing) = PROGRAMS.iter().find(|name| !fresh.join(name).is_file()) {
        return Err(format!("the package lacks {missing}").into());
    }
    swap(folder, &fresh)?;
    // The rest is for people to read; an old copy of it does no harm.
    for name in [MARKER, "LICENSE", "START HERE.txt"] {
        let _ = fs::copy(fresh.join(name), folder.join(name));
    }
    Ok(())
}

/// All programs or none: a half-updated set could not talk to each other.
fn swap(folder: &Path, fresh: &Path) -> Result {
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut move_all = || -> std::io::Result<()> {
        for name in PROGRAMS {
            let (live, old) = (folder.join(name), folder.join(format!("{name}.old")));
            if live.exists() {
                fs::rename(&live, &old)?;
                moved.push((old, live.clone()));
            }
            fs::rename(fresh.join(name), &live)?;
            moved.push((live, fresh.join(name)));
        }
        Ok(())
    };
    let result = move_all();
    if result.is_err() {
        for (from, to) in moved.iter().rev() {
            let _ = fs::rename(from, to);
        }
    }
    Ok(result?)
}

/// Lets a running wallpaper carry on with the new daemon.
fn restart(folder: &Path) -> Result {
    let Ok(status) = daemon::command("status") else { return Ok(()) };
    daemon::stop_quietly()?;
    let mut fresh = Command::new(folder.join("glyphwalld.exe"));
    if status.lines().any(|line| line == "tray: off") {
        fresh.arg("--no-tray");
    }
    process::keep_streams();
    fresh
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS)
        .spawn()?;
    Ok(())
}

fn fetch(url: &str) -> Result<Vec<u8>> {
    let out = system("curl.exe")?
        .args(["--fail", "--silent", "--show-error", "--location", "--max-time", "600"])
        .args(["--proto", "=https,file", "--proto-redir", "=https"])
        .arg(url)
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned().into());
    }
    Ok(out.stdout)
}

/// A tool of Windows itself, by its full path so no namesake elsewhere is picked up.
fn system(name: &str) -> Result<Command> {
    let windows = env::var_os("SystemRoot").ok_or("SystemRoot is not set")?;
    let mut command = Command::new(PathBuf::from(windows).join("System32").join(name));
    command.creation_flags(CREATE_NO_WINDOW);
    Ok(command)
}
