//! Settings file (`key = value` lines) and well-known directories.

use crate::effect::{Effect, EFFECT_PAUSE_RANGE};
use crate::format::parse_rgb;
use crate::hotkey::{Hotkey, ALT, CTRL, SHIFT};
use crate::mouse::Mouse;
use crate::policy::Rules;
use crate::{builtin_id, BUILTINS, CELL_RANGE, FPS_CAPS};
use std::path::{Path, PathBuf};
use std::{env, fs, io};

pub const DEFAULT_CACHE_MB: u64 = 128;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Wallpaper {
    Builtin(&'static str),
    File(PathBuf),
}

/// A picture or video shown as it is, without being turned into letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plain {
    Picture,
    Video,
    /// Made in the editor; see [`crate::design`].
    Design,
}

pub const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];
pub const VIDEOS: [&str; 7] = ["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv"];

impl Plain {
    /// `None` for wallpapers made of letters.
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        let is = |list: &[&str]| list.contains(&extension.as_str());
        if is(&PICTURES) {
            Some(Plain::Picture)
        } else if extension == crate::design::EXTENSION {
            Some(Plain::Design)
        } else {
            is(&VIDEOS).then_some(Plain::Video)
        }
    }
}

impl Wallpaper {
    /// The file to show as it is, if this wallpaper is one.
    pub fn plain(&self) -> Option<&Path> {
        match self {
            Wallpaper::File(path) => Plain::of(path).map(|_| path.as_path()),
            Wallpaper::Builtin(_) => None,
        }
    }

    /// Accepts a built-in name or a path.
    pub fn parse(s: &str) -> Self {
        let s = s.trim();
        builtin_id(s).map_or_else(|| Wallpaper::File(PathBuf::from(s)), Wallpaper::Builtin)
    }

    pub fn name(&self) -> String {
        match self {
            Wallpaper::Builtin(id) => BUILTINS
                .iter()
                .find(|(b, _)| b == id)
                .map_or_else(|| id.to_string(), |(_, name)| name.to_string()),
            Wallpaper::File(path) => {
                path.file_stem().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
            }
        }
    }
}

impl std::fmt::Display for Wallpaper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Wallpaper::Builtin(id) => f.write_str(id),
            Wallpaper::File(path) => write!(f, "{}", path.display()),
        }
    }
}

/// How one picture or video is played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tune {
    /// Percent of its own speed, 25 to 200.
    pub speed: u16,
    /// Mirrored left to right.
    pub flip: bool,
    /// Percent; zero: silent, and no sound is decoded.
    pub volume: u8,
}

impl Default for Tune {
    fn default() -> Self {
        Self { speed: 100, flip: false, volume: 0 }
    }
}

impl Tune {
    pub fn new(speed: u16, flip: bool, volume: u8) -> Option<Self> {
        ((25..=200).contains(&speed) && volume <= 100).then_some(Self { speed, flip, volume })
    }

    /// `speed,flip,volume,file`: the file last, as it may hold commas.
    fn parse(s: &str) -> Option<(PathBuf, Self)> {
        let mut parts = s.splitn(4, ',');
        let speed = parts.next()?.trim().parse().ok()?;
        let flip = parts.next()?.trim().parse().ok()?;
        let volume = parts.next()?.trim().parse().ok()?;
        let file = parts.next()?.trim();
        Some((PathBuf::from(file), Self::new(speed, flip, volume)?)).filter(|_| !file.is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// For every screen without one of its own.
    pub wallpaper: Wallpaper,
    /// Screens with a wallpaper of their own, by the id that `glyphwall-win` gives them. Screens
    /// that are not connected right now keep their place.
    pub screens: Vec<(String, Wallpaper)>,
    pub fps: u32,
    /// What happens at the mouse pointer.
    pub mouse: Mouse,
    /// Its colour; `None`: whatever suits the wallpaper.
    pub mouse_color: Option<u32>,
    pub rules: Rules,
    /// Cell height of the built-in wallpapers in pixels at 100 % scaling; width is half of it.
    pub cell_px: u16,
    /// Built-in wallpapers use ASCII letters; otherwise Braille dots and katakana.
    pub letters: bool,
    /// Overrides the palette of the built-in wallpapers.
    pub tint: Option<u32>,
    /// How the wallpaper breaks apart and rebuilds itself.
    pub effect: Effect,
    /// Seconds between two runs of it; zero: only when the wallpaper changes.
    pub effect_secs: u32,
    /// Colour of flames, streaks and loose letters; `None`: the usual ones.
    pub effect_color: Option<u32>,
    /// Master switch for the shortcuts below.
    pub hotkeys: bool,
    pub hotkey_pause: Option<Hotkey>,
    pub hotkey_next: Option<Hotkey>,
    pub cache_max_mb: u64,
    /// A downloaded release looks for a newer one once a day and installs it.
    pub auto_update: bool,
    /// Minutes until another wallpaper takes over by itself; zero: never.
    pub playlist_minutes: u32,
    pub playlist_shuffle: bool,
    /// Those that take turns, in this order; empty: all of them.
    pub playlist: Vec<Wallpaper>,
    /// Rest while another program can be heard.
    pub pause_sound: bool,
    /// Rest while one of these is in front: file names such as `game.exe`.
    pub pause_apps: Vec<String>,
    /// Pictures and videos that are not played as they come.
    pub tunes: Vec<(PathBuf, Tune)>,
    /// Hide the desktop icons after this many minutes without keyboard or mouse; zero: never.
    pub hide_icons_minutes: u32,
    /// One picture or video across all screens together, not one copy on each.
    pub stretch: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            wallpaper: Wallpaper::Builtin("starfield"),
            screens: Vec::new(),
            fps: 30,
            mouse: Mouse::All,
            mouse_color: None,
            rules: Rules::default(),
            cell_px: 16,
            letters: true,
            tint: None,
            effect: Effect::Mixed,
            effect_secs: 30,
            effect_color: None,
            hotkeys: true,
            // Ctrl+Alt alone is AltGr, which types characters on many keyboards.
            hotkey_pause: Some(Hotkey::new(CTRL | ALT | SHIFT, b'P')),
            hotkey_next: Some(Hotkey::new(CTRL | ALT | SHIFT, b'N')),
            cache_max_mb: DEFAULT_CACHE_MB,
            auto_update: true,
            playlist_minutes: 0,
            playlist_shuffle: false,
            playlist: Vec::new(),
            pause_sound: false,
            pause_apps: Vec::new(),
            tunes: Vec::new(),
            hide_icons_minutes: 0,
            stretch: false,
        }
    }
}

impl Config {
    /// Parses settings. Unknown keys and bad values fall back to defaults instead of failing, so a
    /// typo never leaves the user without a wallpaper; each problem is reported in the list.
    pub fn parse(text: &str) -> (Self, Vec<String>) {
        let mut c = Self::default();
        let mut problems = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let ok = line.split_once('=').is_some_and(|(k, v)| c.set(k.trim(), v.trim()));
            if !ok {
                problems.push(format!("line {}: ignored {line:?}", n + 1));
            }
        }
        (c, problems)
    }

    pub fn wallpaper_on(&self, screen: &str) -> &Wallpaper {
        self.screens.iter().find(|(id, _)| id == screen).map_or(&self.wallpaper, |(_, w)| w)
    }

    pub fn tune(&self, file: &Path) -> Tune {
        self.tunes.iter().find(|(f, _)| f == file).map_or_else(Tune::default, |t| t.1)
    }

    pub fn set_tune(&mut self, file: &Path, tune: Tune) {
        self.tunes.retain(|(f, _)| f != file);
        if tune != Tune::default() {
            self.tunes.push((file.to_path_buf(), tune));
        }
    }

    /// Changes one screen, or with `None` all of them.
    pub fn put(&mut self, wallpaper: Wallpaper, screen: Option<&str>) {
        let Some(screen) = screen else {
            self.screens.clear();
            self.wallpaper = wallpaper;
            return;
        };
        self.screens.retain(|(id, _)| id != screen);
        self.screens.push((screen.to_owned(), wallpaper));
    }

    fn set(&mut self, key: &str, value: &str) -> bool {
        fn put<T>(slot: &mut T, value: Option<T>) -> bool {
            value.map(|v| *slot = v).is_some()
        }
        let flag = match value {
            "true" | "on" | "yes" | "1" => Some(true),
            "false" | "off" | "no" | "0" => Some(false),
            _ => None,
        };
        let hotkey = || match value {
            "none" => Some(None),
            _ => Hotkey::parse(value).map(Some),
        };
        if let Some(screen) = key.strip_prefix("wallpaper@") {
            let good = !screen.is_empty() && !value.is_empty();
            if good {
                self.put(Wallpaper::parse(value), Some(screen));
            }
            return good;
        }
        match key {
            "wallpaper" => !value.is_empty() && put(&mut self.wallpaper, Some(Wallpaper::parse(value))),
            "fps" => put(&mut self.fps, parse_fps(value)),
            "mouse" => put(&mut self.mouse, Mouse::parse(value)),
            // The on/off switch of earlier versions.
            "cursor" => put(&mut self.mouse, flag.map(|on| if on { Mouse::All } else { Mouse::Off })),
            "mouse_color" => put(&mut self.mouse_color, parse_color(value)),
            "effect_color" => put(&mut self.effect_color, parse_color(value)),
            "pause_fullscreen" => put(&mut self.rules.fullscreen, flag),
            "pause_occluded" => put(&mut self.rules.occluded, flag),
            "pause_battery_saver" => put(&mut self.rules.battery_saver, flag),
            "pause_remote" => put(&mut self.rules.remote, flag),
            "cell_px" => put(&mut self.cell_px, parse_cell_px(value)),
            "letters" => put(&mut self.letters, flag),
            "tint" => put(&mut self.tint, parse_color(value)),
            "effect" => put(&mut self.effect, Effect::parse(value)),
            "effect_secs" => put(&mut self.effect_secs, parse_effect_secs(value)),
            "hotkeys" => put(&mut self.hotkeys, flag),
            "hotkey_pause" => put(&mut self.hotkey_pause, hotkey()),
            "hotkey_next" => put(&mut self.hotkey_next, hotkey()),
            "auto_update" => put(&mut self.auto_update, flag),
            "hide_icons_minutes" => put(&mut self.hide_icons_minutes, value.parse().ok().filter(|m| *m <= 1440)),
            "stretch" => put(&mut self.stretch, flag),
            "tune" => Tune::parse(value).map(|(file, tune)| self.set_tune(&file, tune)).is_some(),
            "pause_sound" => put(&mut self.pause_sound, flag),
            "pause_apps" => put(&mut self.pause_apps, Some(parse_apps(value))),
            "playlist_minutes" => put(&mut self.playlist_minutes, parse_playlist_minutes(value)),
            "playlist_shuffle" => put(&mut self.playlist_shuffle, flag),
            "playlist" => put(&mut self.playlist, Some(parse_playlist(value))),
            "cache_max_mb" => put(&mut self.cache_max_mb, value.parse().ok()),
            _ => false,
        }
    }

    pub fn load(path: &Path) -> (Self, Vec<String>) {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (Self::default(), Vec::new()),
            Err(e) => (Self::default(), vec![format!("{}: {e}", path.display())]),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let temp = path.with_extension("tmp");
        fs::write(&temp, self.to_string())?;
        fs::rename(&temp, path)
    }
}

impl std::fmt::Display for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "# GlyphWall settings. The daemon rewrites this file when you use the tray.")?;
        let names: Vec<_> = BUILTINS.iter().map(|(id, _)| *id).collect();
        writeln!(f, "# wallpaper: a path to a .gwall file or one of {}", names.join(", "))?;
        writeln!(f, "wallpaper = {}", self.wallpaper)?;
        for (screen, wallpaper) in &self.screens {
            writeln!(f, "wallpaper@{screen} = {wallpaper}")?;
        }
        writeln!(f, "# fps: 10, 15, 24, 30 or 60")?;
        writeln!(f, "fps = {}", self.fps)?;
        writeln!(f, "# mouse: all, spotlight, ripples, trail, scatter, depth or off")?;
        writeln!(f, "mouse = {}", self.mouse.id())?;
        writeln!(f, "# mouse_color, effect_color: auto or #rrggbb")?;
        writeln!(f, "mouse_color = {}", color_text(self.mouse_color))?;
        writeln!(f, "effect_color = {}", color_text(self.effect_color))?;
        writeln!(f, "pause_fullscreen = {}", self.rules.fullscreen)?;
        writeln!(f, "pause_occluded = {}", self.rules.occluded)?;
        writeln!(f, "pause_battery_saver = {}", self.rules.battery_saver)?;
        writeln!(f, "pause_remote = {}", self.rules.remote)?;
        writeln!(f, "# hide_icons_minutes: hide desktop icons while you are away; 0 = never")?;
        writeln!(f, "hide_icons_minutes = {}", self.hide_icons_minutes)?;
        writeln!(f, "# stretch: one picture or video across all screens")?;
        writeln!(f, "stretch = {}", self.stretch)?;
        for (file, t) in &self.tunes {
            writeln!(f, "tune = {},{},{},{}", t.speed, t.flip, t.volume, file.display())?;
        }
        writeln!(f, "pause_sound = {}", self.pause_sound)?;
        writeln!(f, "# pause_apps: programs to rest behind, such as game.exe|obs64.exe")?;
        writeln!(f, "pause_apps = {}", self.pause_apps.join("|"))?;
        writeln!(f, "# cell_px: glyph height of built-in wallpapers at 100% scaling (8-64)")?;
        writeln!(f, "cell_px = {}", self.cell_px)?;
        writeln!(f, "# letters: draw built-in wallpapers with ASCII letters; false for dots and katakana")?;
        writeln!(f, "letters = {}", self.letters)?;
        writeln!(f, "# tint: auto or #rrggbb, built-in wallpapers only")?;
        writeln!(f, "tint = {}", color_text(self.tint))?;
        writeln!(f, "# effect: off, mixed, scramble, fall, slide or burn")?;
        writeln!(f, "effect = {}", self.effect.id())?;
        writeln!(f, "# effect_secs: pause between two runs; 0 = only when the wallpaper changes")?;
        writeln!(f, "effect_secs = {}", self.effect_secs)?;
        writeln!(f, "hotkeys = {}", self.hotkeys)?;
        writeln!(f, "# hotkey_*: none, or a key with ctrl, alt, shift, win, such as ctrl+alt+shift+p")?;
        for (name, hotkey) in [("pause", self.hotkey_pause), ("next", self.hotkey_next)] {
            match hotkey {
                Some(h) => writeln!(f, "hotkey_{name} = {h}")?,
                None => writeln!(f, "hotkey_{name} = none")?,
            }
        }
        writeln!(f, "# auto_update: fetch and install new releases from GitHub, once a day")?;
        writeln!(f, "auto_update = {}", self.auto_update)?;
        writeln!(f, "# playlist_minutes: change the wallpaper this often; 0 = never")?;
        writeln!(f, "playlist_minutes = {}", self.playlist_minutes)?;
        writeln!(f, "playlist_shuffle = {}", self.playlist_shuffle)?;
        writeln!(f, "# playlist: wallpapers that take turns, separated by |; empty = all of them")?;
        writeln!(f, "playlist = {}", playlist_text(&self.playlist))?;
        writeln!(f, "cache_max_mb = {}", self.cache_max_mb)
    }
}

/// `auto` or `#rrggbb`.
pub fn parse_color(s: &str) -> Option<Option<u32>> {
    if s == "auto" {
        Some(None)
    } else {
        parse_rgb(s).map(Some)
    }
}

pub fn color_text(color: Option<u32>) -> String {
    color.map_or_else(|| "auto".into(), |rgb| format!("#{rgb:06x}"))
}

pub fn parse_fps(s: &str) -> Option<u32> {
    s.parse().ok().filter(|v| FPS_CAPS.contains(v))
}

pub fn parse_cell_px(s: &str) -> Option<u16> {
    s.parse().ok().filter(|v| CELL_RANGE.contains(v))
}

pub fn parse_effect_secs(s: &str) -> Option<u32> {
    s.parse().ok().filter(|v| EFFECT_PAUSE_RANGE.contains(v))
}

pub fn parse_playlist_minutes(s: &str) -> Option<u32> {
    s.parse().ok().filter(|v| crate::playlist::MINUTES.contains(v))
}

/// Program names separated by `|`.
pub fn parse_apps(s: &str) -> Vec<String> {
    s.split('|').filter_map(app_name).collect()
}

/// The file name of a program, from a name or a path; `.exe` may be left out.
pub fn app_name(s: &str) -> Option<String> {
    let name = s.trim().trim_matches('"').rsplit(['\\', '/']).next()?.trim().to_ascii_lowercase();
    match name.as_str() {
        "" => None,
        n if n.ends_with(".exe") => Some(name),
        _ => Some(format!("{name}.exe")),
    }
}

/// Names and paths separated by `|`, which no Windows path contains.
pub fn parse_playlist(s: &str) -> Vec<Wallpaper> {
    s.split('|').map(str::trim).filter(|s| !s.is_empty()).map(Wallpaper::parse).collect()
}

pub fn playlist_text(list: &[Wallpaper]) -> String {
    list.iter().map(Wallpaper::to_string).collect::<Vec<_>>().join("|")
}

/// Where GlyphWall keeps its files. `GLYPHWALL_HOME` overrides the default for portable installs
/// and tests.
#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    pub fn discover() -> Self {
        let root = env::var_os("GLYPHWALL_HOME").map(PathBuf::from).unwrap_or_else(|| {
            let base = env::var_os("LOCALAPPDATA").map_or_else(env::temp_dir, PathBuf::from);
            base.join("GlyphWall")
        });
        Self { root }
    }

    pub fn config(&self) -> PathBuf {
        self.root.join("config.ini")
    }

    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }

    /// `.gwall` files in here show up in the tray menu.
    pub fn library(&self) -> PathBuf {
        self.root.join("library")
    }

    /// Every wallpaper in the library, sorted by name.
    pub fn wallpapers(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = fs::read_dir(self.library())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| Plain::of(p).is_some() || p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gwall")))
            .collect();
        files.sort();
        files
    }

    /// Where to put a new wallpaper: `name.gwall`, or `name (2).gwall` and so on. Adding one never
    /// replaces another, and characters that Windows forbids in file names are replaced.
    pub fn new_wallpaper(&self, name: &str) -> PathBuf {
        self.new_file(name, "gwall")
    }

    /// A name in the library that no file has yet.
    pub fn new_file(&self, name: &str, extension: &str) -> PathBuf {
        let safe = |c: char| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c };
        let mut name: String = name.trim().chars().take(100).map(safe).collect();
        name.truncate(name.trim_end_matches(['.', ' ']).len());
        const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
        let lower = name.to_ascii_lowercase();
        let numbered = lower.len() == 4 && (lower.starts_with("com") || lower.starts_with("lpt"));
        if name.is_empty() {
            name.push_str("Wallpaper");
        } else if numbered || DEVICES.contains(&lower.as_str()) {
            name.insert(0, '_');
        }
        let library = self.library();
        let candidate = |n: u32| match n {
            1 => library.join(format!("{name}.{extension}")),
            n => library.join(format!("{name} ({n}).{extension}")),
        };
        (1..).map(candidate).find(|p| !p.exists()).unwrap_or_else(|| candidate(1))
    }

    pub fn log(&self) -> PathBuf {
        self.root.join("glyphwalld.log")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let config = Config {
            auto_update: false,
            wallpaper: Wallpaper::File(r"C:\My Walls\a = b.gwall".into()),
            screens: vec![
                ("GSM5B08#5&2e1a&0&UID4352".into(), Wallpaper::Builtin("rain")),
                ("DISPLAY2".into(), Wallpaper::File(r"D:\x y.gwall".into())),
            ],
            fps: 24,
            mouse: Mouse::Trail,
            mouse_color: Some(0xff0080),
            rules: Rules { occluded: false, remote: false, ..Rules::default() },
            cell_px: 20,
            letters: false,
            tint: Some(0x00ff41),
            effect: Effect::Burn,
            effect_secs: 300,
            effect_color: Some(0x123456),
            hotkeys: false,
            hotkey_pause: Hotkey::parse("win+shift+f9"),
            hotkey_next: None,
            cache_max_mb: 64,
            tunes: vec![(r"C:\a, b = c.mp4".into(), Tune { speed: 150, flip: true, volume: 40 })],
            hide_icons_minutes: 5,
            stretch: true,
            pause_sound: true,
            pause_apps: vec!["game.exe".into(), "obs64.exe".into()],
            playlist_minutes: 15,
            playlist_shuffle: true,
            playlist: vec![Wallpaper::Builtin("rain"), Wallpaper::File(r"C:\My Walls\a = b.gwall".into())],
        };
        assert_eq!(Config::parse(&config.to_string()), (config, vec![]));
        assert_eq!(Config::parse(&Config::default().to_string()).0, Config::default());
    }

    #[test]
    fn programs_are_named_however_they_are_written() {
        assert_eq!(parse_apps(r#"Game | "C:\Program Files\OBS\obs64.EXE" ||"#), ["game.exe", "obs64.exe"]);
    }

    #[test]
    fn a_screen_follows_the_rest_until_it_has_its_own() {
        let (rain, ripple) = (Wallpaper::Builtin("rain"), Wallpaper::Builtin("ripple"));
        let mut config = Config::default();
        config.put(rain.clone(), Some("left"));
        assert_eq!(config.wallpaper_on("left"), &rain);
        assert_eq!(config.wallpaper_on("right"), &Wallpaper::Builtin("starfield"));
        config.put(ripple.clone(), Some("left"));
        assert_eq!(config.screens.len(), 1);
        config.put(rain.clone(), None);
        assert_eq!((config.wallpaper_on("left"), config.wallpaper_on("right")), (&rain, &rain));
        assert_eq!(Config::parse("wallpaper@ = rain\nwallpaper@left =\n").1.len(), 2);
    }

    #[test]
    fn bad_lines_are_reported_and_skipped() {
        let (config, problems) = Config::parse("fps = 31\nnonsense\ncell_px = 9999\nfps = 60\n");
        assert_eq!(config, Config { fps: 60, ..Config::default() });
        assert_eq!(problems.len(), 3);
    }

    #[test]
    fn settings_from_before_hotkeys_still_load() {
        let (config, problems) = Config::parse("wallpaper = rain\nfps = 24\nhotkey_next = p\n");
        assert!(config.hotkeys && config.hotkey_pause == Config::default().hotkey_pause);
        assert_eq!(config.hotkey_next, Config::default().hotkey_next);
        assert_eq!(problems.len(), 1, "a shortcut without modifiers is refused");
    }

    #[test]
    fn the_old_cursor_switch_still_works() {
        assert_eq!(Config::parse("cursor = false").0.mouse, Mouse::Off);
        assert_eq!(Config::parse("cursor = true").0.mouse, Mouse::All);
        assert_eq!(Config::parse("mouse_color = blue").1.len(), 1);
    }

    #[test]
    fn new_wallpapers_never_replace_others() {
        let root = env::temp_dir().join(format!("glyphwall-names-{}", std::process::id()));
        let paths = Paths { root: root.clone() };
        fs::create_dir_all(paths.library()).unwrap();
        let mut names = Vec::new();
        for name in ["my.cat", "my.cat", "my.cat", " a/b: c. ", "", "NUL"] {
            let path = paths.new_wallpaper(name);
            fs::write(&path, b"").unwrap();
            names.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
        let listed = paths.wallpapers().len();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(names[..3], ["my.cat.gwall", "my.cat (2).gwall", "my.cat (3).gwall"]);
        assert_eq!(names[3..], ["a_b_ c.gwall", "Wallpaper.gwall", "_NUL.gwall"]);
        assert_eq!(listed, 6);
    }

    #[test]
    fn builtin_names_and_aliases() {
        assert_eq!(Wallpaper::parse("Matrix"), Wallpaper::Builtin("rain"));
        assert_eq!(Wallpaper::parse("builtin:ripple"), Wallpaper::Builtin("ripple"));
        assert_eq!(Wallpaper::parse("x.gwall"), Wallpaper::File("x.gwall".into()));
        assert_eq!(Wallpaper::parse("x.gwall").name(), "x");
    }
}
