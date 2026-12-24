//! What installing and removing do. Everything is per user, so nothing asks for administrator
//! rights. Removing deletes only files that installing put there, never a whole folder's content.

use glyphwall_core::update::{MARKER, PROGRAMS};
use glyphwall_win::autostart::Autostart;
use glyphwall_win::{installed, ipc};
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const UNINSTALLER: &str = "uninstall.exe";
const EXTRAS: [&str; 3] = [MARKER, "LICENSE", "START HERE.txt"];
const PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.xz"));
const SHORTCUT: &str = "GlyphWall.lnk";

/// Where things go outside the program folder, so that tests can put them elsewhere.
pub struct Places {
    pub start_menu: PathBuf,
    pub desktop: PathBuf,
    pub registry: String,
}

impl Places {
    pub fn real() -> Self {
        let var = |name: &str| PathBuf::from(env::var_os(name).unwrap_or_default());
        Self {
            start_menu: var("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs"),
            desktop: crate::shortcut::desktop().unwrap_or_else(|| var("USERPROFILE").join("Desktop")),
            registry: installed::UNINSTALL_KEY.into(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Options {
    pub autostart: bool,
    pub desktop: bool,
}

pub fn default_folder() -> PathBuf {
    let local = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default());
    local.join("Programs").join("GlyphWall")
}

/// The folder of an earlier install, to be updated in place.
pub fn previous_folder(places: &Places) -> Option<PathBuf> {
    installed::text(&places.registry, "InstallLocation").map(PathBuf::from)
}

/// Closes a running wallpaper, so its files can be replaced; restores the desktop on the way.
pub fn stop_wallpaper() -> io::Result<()> {
    let timeout = Duration::from_secs(5);
    if ipc::request("stop", timeout)?.is_none() {
        return Ok(());
    }
    let deadline = Instant::now() + timeout;
    while matches!(ipc::request("status", timeout), Ok(Some(_))) {
        if Instant::now() > deadline {
            return Err(io::Error::other("GlyphWall did not close; quit it from the tray and try again"));
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// A running program can be renamed but not overwritten, so an old one steps aside first.
fn put(folder: &Path, name: &str, data: &[u8]) -> io::Result<()> {
    let (target, old) = (folder.join(name), folder.join(format!("{name}.old")));
    let _ = fs::remove_file(&old);
    if fs::remove_file(&target).is_err() && target.exists() {
        fs::rename(&target, &old)?;
    }
    fs::write(target, data)
}

/// The wanted files of the package by their bare names, so nothing in it can reach elsewhere.
fn unpack(package: impl Read + Seek, folder: &Path) -> io::Result<Vec<String>> {
    let mut zip = zip::ZipArchive::new(package)?;
    let mut done = Vec::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i)?;
        let name = file.name().rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
        if PROGRAMS.contains(&name.as_str()) || EXTRAS.contains(&name.as_str()) {
            let mut data = Vec::new();
            file.read_to_end(&mut data)?;
            put(folder, &name, &data)?;
            done.push(name);
        }
    }
    Ok(done)
}

/// Without a package inside, the programs beside the installer are the ones to install.
fn copy_neighbours(folder: &Path) -> io::Result<Vec<String>> {
    let exe = env::current_exe()?;
    let here = exe.parent().ok_or_else(|| io::Error::other("the installer has no folder"))?;
    let mut done = Vec::new();
    for name in PROGRAMS.into_iter().chain(EXTRAS) {
        if let Ok(data) = fs::read(here.join(name)) {
            put(folder, name, &data)?;
            done.push(name.to_owned());
        }
    }
    Ok(done)
}

pub fn install(folder: &Path, options: Options, places: &Places) -> io::Result<()> {
    if !folder.is_absolute() || folder.parent().is_none() {
        return Err(io::Error::other("choose a folder such as the one suggested"));
    }
    fs::create_dir_all(folder)?;
    let done = match PAYLOAD.is_empty() {
        true => copy_neighbours(folder)?,
        false => {
            let mut package = Vec::new();
            liblzma::read::XzDecoder::new(PAYLOAD).read_to_end(&mut package)?;
            unpack(io::Cursor::new(package), folder)?
        }
    };
    register(folder, &done, options, places)
}

/// Everything after the programs are in place.
fn register(folder: &Path, done: &[String], options: Options, places: &Places) -> io::Result<()> {
    if let Some(missing) = PROGRAMS.iter().find(|p| !done.iter().any(|d| d == *p)) {
        return Err(io::Error::other(format!("this installer lacks {missing}")));
    }
    let uninstaller = folder.join(UNINSTALLER);
    put(folder, UNINSTALLER, &fs::read(env::current_exe()?)?)?;

    let window = folder.join("glyphwall-ui.exe");
    fs::create_dir_all(&places.start_menu)?;
    crate::shortcut::create(&places.start_menu.join(SHORTCUT), &window)?;
    if options.desktop {
        crate::shortcut::create(&places.desktop.join(SHORTCUT), &window)?;
    }
    let daemon = folder.join("glyphwalld.exe");
    let auto = Autostart::default();
    if options.autostart {
        auto.enable(&daemon, &[])?;
    } else if auto.is_enabled(&daemon) {
        auto.disable()?;
    }

    let key = &places.registry;
    let quoted = format!("\"{}\"", uninstaller.display());
    let size: u64 = done.iter().filter_map(|n| fs::metadata(folder.join(n)).ok()).map(|m| m.len()).sum();
    for (name, value) in [
        ("DisplayName", "GlyphWall".to_owned()),
        ("DisplayVersion", VERSION.to_owned()),
        ("Publisher", "FERRUM-FIST".to_owned()),
        ("DisplayIcon", window.display().to_string()),
        ("InstallLocation", folder.display().to_string()),
        ("UninstallString", format!("{quoted} --uninstall")),
        ("QuietUninstallString", format!("{quoted} --uninstall --quiet")),
        ("URLInfoAbout", "https://github.com/FERRUM-FIST/glyphwall".to_owned()),
    ] {
        installed::set_text(key, name, &value)?;
    }
    installed::set_number(key, "EstimatedSize", (size / 1024) as u32)?;
    installed::set_number(key, "NoModify", 1)?;
    installed::set_number(key, "NoRepair", 1)
}

/// Takes away what `install` put there. The running uninstaller and its folder are left for
/// [`remove_self`].
pub fn uninstall(folder: &Path, with_data: Option<&Path>, places: &Places) -> io::Result<()> {
    let auto = Autostart::default();
    if auto.is_enabled(&folder.join("glyphwalld.exe")) {
        auto.disable()?;
    }
    for shortcut in [places.start_menu.join(SHORTCUT), places.desktop.join(SHORTCUT)] {
        let _ = fs::remove_file(shortcut);
    }
    for name in PROGRAMS.into_iter().chain(EXTRAS) {
        for file in [folder.join(name), folder.join(format!("{name}.old"))] {
            match fs::remove_file(&file) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    return Err(io::Error::new(e.kind(), format!("{}: close GlyphWall and try again", file.display())));
                }
                _ => {}
            }
        }
    }
    let _ = fs::remove_file(folder.join(format!("{UNINSTALLER}.old")));
    if let Some(data) = with_data {
        let _ = fs::remove_dir_all(data);
    }
    installed::remove(&places.registry)
}

/// A program cannot delete itself, so the command prompt does it a moment after we are gone. The
/// folder goes only if nothing else is in it.
pub fn remove_self(folder: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let uninstaller = folder.join(UNINSTALLER);
    let system = PathBuf::from(env::var_os("SystemRoot").unwrap_or_default()).join("System32");
    std::process::Command::new(system.join("cmd.exe"))
        .raw_arg(format!(
            "/d /c ping -n 3 127.0.0.1 >nul & del /f /q \"{}\" & rmdir \"{}\"",
            uninstaller.display(),
            folder.display()
        ))
        .current_dir(system)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn installs_and_removes_without_touching_other_files() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("app folder");
        let places = Places {
            start_menu: root.path().join("menu"),
            desktop: root.path().join("desktop"),
            registry: format!(r"Software\GlyphWall-setup-test-{}", std::process::id()),
        };
        fs::create_dir_all(&places.desktop).unwrap();
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("mine.txt"), "keep").unwrap();

        let mut package = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for name in PROGRAMS.into_iter().chain(EXTRAS).chain(["../stray.exe"]) {
            package.start_file(format!("GlyphWall-x/{name}"), zip::write::SimpleFileOptions::default()).unwrap();
            package.write_all(name.as_bytes()).unwrap();
        }
        let package = package.finish().unwrap();
        let done = unpack(package, &folder).unwrap();
        assert_eq!(done.len(), PROGRAMS.len() + EXTRAS.len(), "nothing but the known names");
        assert!(!root.path().join("stray.exe").exists() && !folder.join("stray.exe").exists());

        let options = Options { autostart: false, desktop: true };
        register(&folder, &done, options, &places).unwrap();
        assert!(folder.join(UNINSTALLER).is_file());
        assert!(places.start_menu.join(SHORTCUT).is_file() && places.desktop.join(SHORTCUT).is_file());
        assert_eq!(previous_folder(&places), Some(folder.clone()));
        assert_eq!(installed::text(&places.registry, "DisplayVersion").as_deref(), Some(VERSION));

        uninstall(&folder, None, &places).unwrap();
        assert!(folder.join("mine.txt").is_file(), "what was there before stays");
        assert!(PROGRAMS.iter().all(|p| !folder.join(p).exists()));
        assert!(!places.start_menu.join(SHORTCUT).exists() && !places.desktop.join(SHORTCUT).exists());
        assert_eq!(previous_folder(&places), None);
    }
}
