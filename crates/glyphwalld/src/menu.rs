//! Builds the tray menu from the current settings.

use crate::add::STYLES;
use glyphwall_core::config::{Config, Paths, Wallpaper};
use glyphwall_core::effect::EFFECT_PAUSES;
use glyphwall_core::mouse::{Mouse, COLORS};
use glyphwall_core::playlist;
use glyphwall_core::{Effect, Hotkey, BUILTINS, CELL_SIZES, FPS_CAPS};
use glyphwall_win::tray::Item;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const PAUSE: u16 = 1;
const OPEN: u16 = 2;
const LIBRARY: u16 = 3;
const EXIT: u16 = 4;
const NEXT: u16 = 6;
const AUTOSTART: u16 = 7;
const HOTKEYS: u16 = 8;
const WINDOW: u16 = 9;
const RULE: u16 = 10;
const AUTO_UPDATE: u16 = 15;
const CHECK_UPDATE: u16 = 16;
const FPS: u16 = 20;
const CELL: u16 = 40;
const ADD: u16 = 60;
const EFFECT: u16 = 70;
const EFFECT_PAUSE: u16 = 80;
const BUILTIN: u16 = 100;
const KEEP: u16 = 17;
const REVERT: u16 = 18;
const PAUSE_SOUND: u16 = 19;
const PLAYLIST: u16 = 370;
const SHUFFLE: u16 = 390;
const MOUSE: u16 = 300;
/// Each followed by the colours: automatic first.
const MOUSE_COLOR: u16 = 320;
const EFFECT_COLOR: u16 = 340;
const FILE: u16 = 1000;
const MAX_FILES: usize = 100;
/// Two hundred ids per screen: built-ins, then files.
const SCREEN: u16 = 2000;
const PER_SCREEN: u16 = 200;
const MAX_SCREENS: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    TogglePause,
    OpenFile,
    /// Import a picture or video in this style.
    Add(usize),
    OpenLibrary,
    Exit,
    Mouse(Mouse),
    MouseColor(Option<u32>),
    EffectColor(Option<u32>),
    ToggleRule(usize),
    TogglePauseSound,
    NextWallpaper,
    /// Keep the wallpaper on approval, or go back.
    EndTrial(bool),
    PlaylistEvery(u32),
    ToggleShuffle,
    ToggleAutostart,
    ToggleHotkeys,
    ToggleAutoUpdate,
    CheckUpdate,
    Fps(u32),
    CellSize(u16),
    Effect(Effect),
    EffectPause(u32),
    OpenWindow,
    /// On every screen.
    Set(Wallpaper),
    SetOn(usize, Wallpaper),
}

/// What the menu shows besides the settings.
#[derive(Clone, Copy, Debug, Default)]
pub struct State {
    pub user_paused: bool,
    pub autostart: bool,
    /// Whether the pause and next shortcuts are really ours.
    pub pause_key: bool,
    pub next_key: bool,
    /// A downloaded release, which can replace itself.
    pub updatable: bool,
    /// A wallpaper is on approval.
    pub trying: bool,
}

/// The files in the library, sorted, plus those on a screen that live elsewhere.
fn files(config: &Config, paths: &Paths) -> Vec<PathBuf> {
    let mut files = paths.wallpapers();
    // A file opened from elsewhere is listed as well, so the check mark is never missing.
    for shown in std::iter::once(&config.wallpaper).chain(config.screens.iter().map(|s| &s.1)) {
        match shown {
            Wallpaper::File(path) if !files.contains(path) => files.push(path.clone()),
            _ => {}
        }
    }
    files.sort();
    files
}

/// What to try after this wallpaper: the playlist, or everything in menu order.
pub fn following(current: &Wallpaper, config: &Config, paths: &Paths) -> Vec<Wallpaper> {
    let mut all: Vec<Wallpaper> = BUILTINS.iter().map(|(id, _)| Wallpaper::Builtin(id)).collect();
    all.extend(files(config, paths).into_iter().map(Wallpaper::File));
    let seed = config.playlist_shuffle.then(|| {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |t| t.as_nanos() as u64)
    });
    playlist::following(current, &all, &config.playlist, seed)
}

/// "Automatic" and the colours, with a check mark at the chosen one.
fn colors(first: u16, chosen: Option<u32>) -> Vec<Item> {
    let mut items = vec![Item::check(first, "Automatic", chosen.is_none())];
    items.extend(
        (first + 1..).zip(COLORS).map(|(id, (rgb, name))| Item::check(id, name, chosen == Some(rgb))),
    );
    if let Some(rgb) = chosen.filter(|rgb| COLORS.iter().all(|c| c.0 != *rgb)) {
        items.push(Item::Info(format!("Own colour: #{rgb:06x}")));
    }
    items
}

fn color_at(index: usize) -> Option<Option<u32>> {
    match index.checked_sub(1) {
        None => Some(None),
        Some(i) => COLORS.get(i).map(|c| Some(c.0)),
    }
}

pub struct Menu {
    pub items: Vec<Item>,
    files: Vec<PathBuf>,
}

/// Every wallpaper there is, with a check mark where `shown` says so.
fn wallpapers(builtin: u16, file: u16, files: &[PathBuf], shown: impl Fn(&Wallpaper) -> bool) -> Vec<Item> {
    let mut items: Vec<Item> = (builtin..)
        .zip(BUILTINS)
        .map(|(id, (name, label))| Item::check(id, label, shown(&Wallpaper::Builtin(name))))
        .collect();
    items.push(Item::Separator);
    items.extend((file..).zip(files).map(|(id, path)| {
        let wallpaper = Wallpaper::File(path.clone());
        Item::check(id, wallpaper.name(), shown(&wallpaper))
    }));
    items
}

impl Menu {
    /// `screens`: what every screen is called and shows.
    pub fn build(
        config: &Config,
        paths: &Paths,
        state: State,
        stats: &[String],
        screens: &[(String, Wallpaper)],
    ) -> Self {

        let mut files = files(config, paths);
        files.truncate(MAX_FILES);

        let everywhere = |w: &Wallpaper| match screens {
            [] => config.wallpaper == *w,
            _ => screens.iter().all(|(_, on)| on == w),
        };
        let mut choices = wallpapers(BUILTIN, FILE, &files, everywhere);
        if screens.len() > 1 {
            choices = vec![Item::Submenu { label: "All screens".into(), items: choices }];
            choices.extend(screens.iter().take(MAX_SCREENS).zip(0..).map(|((label, on), i)| {
                let first = SCREEN + i * PER_SCREEN;
                let items = wallpapers(first, first + MAX_FILES as u16, &files, |w| w == on);
                Item::Submenu { label: label.clone(), items }
            }));
            choices.push(Item::Separator);
        }
        choices.push(Item::action(OPEN, "Open .gwall file…"));
        choices.push(Item::action(LIBRARY, "Show library folder"));

        let add = (ADD..)
            .zip(STYLES)
            .map(|(id, (_, label, _))| Item::action(id, format!("{label}…")))
            .collect();
        let fps = (FPS..)
            .zip(FPS_CAPS)
            .map(|(id, cap)| Item::check(id, format!("{cap} FPS"), config.fps == cap))
            .collect();
        let mut cells: Vec<Item> = (CELL..)
            .zip(CELL_SIZES)
            .map(|(id, (px, label))| {
                Item::check(id, format!("{label} ({px} px)"), config.cell_px == px)
            })
            .collect();
        if CELL_SIZES.iter().all(|(px, _)| *px != config.cell_px) {
            cells.push(Item::Info(format!("From config.ini: {} px", config.cell_px)));
        }
        let files_only = match screens {
            [] => matches!(config.wallpaper, Wallpaper::File(_)),
            _ => screens.iter().all(|(_, on)| matches!(on, Wallpaper::File(_))),
        };
        if files_only {
            cells.push(Item::Separator);
            cells.push(Item::Info("Only changes built-in wallpapers".into()));
        }

        let mut effects: Vec<Item> = (EFFECT..)
            .zip(Effect::ALL)
            .map(|(id, (effect, _, label))| Item::check(id, label, config.effect == effect))
            .collect();
        effects.push(Item::Separator);
        effects.extend((EFFECT_PAUSE..).zip(EFFECT_PAUSES).map(|(id, (secs, label))| {
            let label = if secs == 0 { label.to_owned() } else { format!("Every {label}") };
            Item::check(id, label, config.effect_secs == secs)
        }));

        effects.push(Item::Separator);
        effects.push(Item::Submenu { label: "Colour".into(), items: colors(EFFECT_COLOR, config.effect_color) });
        let mut mouse: Vec<Item> = (MOUSE..)
            .zip(Mouse::ALL)
            .map(|(id, (kind, _, label))| Item::check(id, label, config.mouse == kind))
            .collect();
        mouse.push(Item::Separator);
        mouse.push(Item::Submenu { label: "Colour".into(), items: colors(MOUSE_COLOR, config.mouse_color) });

        // Text after a tab is set on the right, where menus show shortcuts.
        let with_key = |label: &str, key: Option<Hotkey>, active: bool| match key {
            Some(key) if active => format!("{label}\t{key}"),
            _ => label.to_owned(),
        };
        let taken = config.hotkeys
            && (config.hotkey_pause.is_some() && !state.pause_key
                || config.hotkey_next.is_some() && !state.next_key);
        let hotkeys =
            if taken { "Global hotkeys (one is used by another program)" } else { "Global hotkeys" };
        let pause = if state.user_paused { "Resume" } else { "Pause" };

        let mut turns: Vec<Item> = (PLAYLIST..)
            .zip(playlist::PAUSES)
            .map(|(id, (minutes, label))| Item::check(id, label, config.playlist_minutes == minutes))
            .collect();
        turns.push(Item::Separator);
        turns.push(Item::check(SHUFFLE, "Shuffle", config.playlist_shuffle));

        let r = &config.rules;
        let rules = [
            ("Fullscreen app", r.fullscreen),
            ("Desktop covered", r.occluded),
            ("Battery saver", r.battery_saver),
            ("Remote desktop", r.remote),
        ];
        let mut rules: Vec<Item> =
            (RULE..).zip(rules).map(|(id, (label, on))| Item::check(id, label, on)).collect();
        rules.push(Item::check(PAUSE_SOUND, "Other sound playing", config.pause_sound));

        let mut items: Vec<Item> = stats.iter().cloned().map(Item::Info).collect();
        if state.trying {
            items.push(Item::Separator);
            items.push(Item::action(KEEP, "Keep this wallpaper"));
            items.push(Item::action(REVERT, "Go back to the one before"));
        }
        items.extend([
            Item::Separator,
            Item::action(WINDOW, "Open GlyphWall…"),
            Item::Submenu { label: "Wallpaper".into(), items: choices },
            Item::Submenu { label: "Change wallpaper by itself".into(), items: turns },
            Item::Submenu { label: "Add picture or video".into(), items: add },
            Item::Submenu { label: "Frame rate cap".into(), items: fps },
            Item::Submenu { label: "Cell size".into(), items: cells },
            Item::Submenu { label: "Break apart and rebuild".into(), items: effects },
            Item::Submenu { label: "Pause when".into(), items: rules },
            Item::Submenu { label: "Mouse effect".into(), items: mouse },
            Item::check(HOTKEYS, hotkeys, config.hotkeys),
            Item::check(AUTOSTART, "Start with Windows", state.autostart),
        ]);
        if state.updatable {
            items.push(Item::check(AUTO_UPDATE, "Update automatically", config.auto_update));
            items.push(Item::action(CHECK_UPDATE, "Check for updates"));
        }
        items.extend([
            Item::Separator,
            Item::action(NEXT, with_key("Next wallpaper", config.hotkey_next, state.next_key)),
            Item::action(PAUSE, with_key(pause, config.hotkey_pause, state.pause_key)),
            Item::action(EXIT, "Exit"),
        ]);
        Self { items, files }
    }

    pub fn resolve(&self, id: u16) -> Option<Choice> {
        let index = |base: u16| (id - base) as usize;
        Some(match id {
            PAUSE => Choice::TogglePause,
            OPEN => Choice::OpenFile,
            LIBRARY => Choice::OpenLibrary,
            EXIT => Choice::Exit,
            NEXT => Choice::NextWallpaper,
            AUTOSTART => Choice::ToggleAutostart,
            HOTKEYS => Choice::ToggleHotkeys,
            WINDOW => Choice::OpenWindow,
            AUTO_UPDATE => Choice::ToggleAutoUpdate,
            CHECK_UPDATE => Choice::CheckUpdate,
            KEEP => Choice::EndTrial(true),
            PAUSE_SOUND => Choice::TogglePauseSound,
            REVERT => Choice::EndTrial(false),
            RULE..FPS => Choice::ToggleRule(index(RULE)),
            FPS..CELL => Choice::Fps(*FPS_CAPS.get(index(FPS))?),
            EFFECT..EFFECT_PAUSE => Choice::Effect(Effect::ALL.get(index(EFFECT))?.0),
            EFFECT_PAUSE..BUILTIN => {
                Choice::EffectPause(EFFECT_PAUSES.get(index(EFFECT_PAUSE))?.0)
            }
            ADD..EFFECT => Choice::Add(Some(index(ADD)).filter(|i| *i < STYLES.len())?),
            CELL..ADD => Choice::CellSize(CELL_SIZES.get(index(CELL))?.0),
            MOUSE..MOUSE_COLOR => Choice::Mouse(Mouse::ALL.get(index(MOUSE))?.0),
            MOUSE_COLOR..EFFECT_COLOR => Choice::MouseColor(color_at(index(MOUSE_COLOR))?),
            EFFECT_COLOR..360 => Choice::EffectColor(color_at(index(EFFECT_COLOR))?),
            SHUFFLE => Choice::ToggleShuffle,
            PLAYLIST..SHUFFLE => Choice::PlaylistEvery(playlist::PAUSES.get(index(PLAYLIST))?.0),
            BUILTIN..FILE => Choice::Set(Wallpaper::Builtin(BUILTINS.get(index(BUILTIN))?.0)),
            FILE..SCREEN => Choice::Set(Wallpaper::File(self.files.get(index(FILE))?.clone())),
            SCREEN.. => {
                let (screen, choice) = (index(SCREEN) / PER_SCREEN as usize, index(SCREEN) % PER_SCREEN as usize);
                let wallpaper = match choice.checked_sub(MAX_FILES) {
                    None => Wallpaper::Builtin(BUILTINS.get(choice)?.0),
                    Some(file) => Wallpaper::File(self.files.get(file)?.clone()),
                };
                Choice::SetOn(screen, wallpaper)
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(items: &[Item], out: &mut Vec<(u16, String, bool)>) {
        for item in items {
            match item {
                Item::Action { id, label, checked } => out.push((*id, label.clone(), *checked)),
                Item::Submenu { items, .. } => walk(items, out),
                _ => {}
            }
        }
    }

    #[test]
    fn every_entry_does_something_and_ids_are_unique() {
        let root = std::env::temp_dir().join(format!("glyphwall-menu-{}", std::process::id()));
        let paths = Paths { root: root.clone() };
        std::fs::create_dir_all(paths.library()).unwrap();
        for name in ["b.gwall", "a.GWALL", "notes.txt"] {
            std::fs::write(paths.library().join(name), b"").unwrap();
        }
        let config = Config {
            wallpaper: Wallpaper::File(r"C:\elsewhere\x.gwall".into()),
            fps: 24,
            ..Config::default()
        };
        let state = State { user_paused: true, autostart: true, pause_key: true, next_key: false, updatable: true, trying: true };
        let menu = Menu::build(&config, &paths, state, &["Active".into()], &[]);
        let next = following(&config.wallpaper, &config, &paths);
        let screens = [("Left".to_owned(), Wallpaper::Builtin("rain")), ("Right".to_owned(), config.wallpaper.clone())];
        let several = Menu::build(&config, &paths, state, &[], &screens);
        std::fs::remove_dir_all(root).unwrap();

        let mut actions = Vec::new();
        walk(&menu.items, &mut actions);
        let mut ids: Vec<u16> = actions.iter().map(|a| a.0).collect();
        for id in &ids {
            assert!(menu.resolve(*id).is_some(), "menu id {id} is not wired");
        }
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), actions.len());
        let checked: Vec<_> = actions.iter().filter(|a| a.2).map(|a| a.1.as_str()).collect();
        for label in ["x", "24 FPS", "Normal (16 px)", "Every 30 seconds", "Start with Windows", "Update automatically"] {
            assert!(checked.contains(&label), "{label} is not checked");
        }
        let labels: Vec<_> = actions.iter().map(|a| a.1.as_str()).collect();
        assert!(labels.contains(&"a") && labels.contains(&"b") && !labels.contains(&"notes"));
        assert!(labels.contains(&"Resume\tCtrl+Alt+Shift+P"));
        assert!(labels.contains(&"Next wallpaper"), "no hint for a shortcut that is not ours");
        assert!(labels.contains(&"Global hotkeys (one is used by another program)"));

        // With two screens there is one list for both and one for each.
        let mut actions = Vec::new();
        walk(&several.items, &mut actions);
        let ids: std::collections::HashSet<u16> = actions.iter().map(|a| a.0).collect();
        assert_eq!(ids.len(), actions.len());
        assert!(ids.iter().all(|id| several.resolve(*id).is_some()));
        let checked = |label: &str| -> Vec<_> {
            actions.iter().filter(|a| a.2 && a.1 == label).map(|a| several.resolve(a.0)).collect()
        };
        assert_eq!(checked("Matrix Rain"), [Some(Choice::SetOn(0, Wallpaper::Builtin("rain")))]);
        assert_eq!(checked("x"), [Some(Choice::SetOn(1, config.wallpaper.clone()))]);

        // From x around through the built-ins to the file before it, without x itself.
        let names: Vec<_> = next.iter().map(Wallpaper::name).collect();
        let expected: Vec<_> = BUILTINS.iter().map(|b| b.1).chain(["a", "b"]).collect();
        assert_eq!(names, expected);
    }

    #[test]
    fn choices_map_back() {
        let paths = Paths { root: "nowhere".into() };
        let config = Config { wallpaper: Wallpaper::Builtin("ripple"), cell_px: 18, ..Config::default() };
        let order: Vec<_> = following(&config.wallpaper, &config, &paths).iter().map(Wallpaper::to_string).collect();
        assert_eq!((order.len(), order[0].as_str()), (BUILTINS.len() - 1, "synthwave"));
        assert_eq!(order[order.len() - 2..], ["starfield", "rain"]);
        let menu = Menu::build(&config, &paths, State::default(), &[], &[]);
        assert_eq!(menu.resolve(CELL + 3), Some(Choice::CellSize(20)));
        assert_eq!(menu.resolve(CELL + 5), None);
        assert_eq!(menu.resolve(ADD + 2), Some(Choice::Add(2)));
        assert_eq!(menu.resolve(ADD + 3), None);
        assert_eq!(menu.resolve(EFFECT + 5), Some(Choice::Effect(Effect::Burn)));
        assert_eq!(menu.resolve(EFFECT + 6), None);
        assert_eq!(menu.resolve(EFFECT_PAUSE + 1), Some(Choice::EffectPause(15)));
        assert_eq!(menu.resolve(WINDOW), Some(Choice::OpenWindow));
        assert_eq!(menu.resolve(FPS + 4), Some(Choice::Fps(60)));
        assert_eq!(menu.resolve(BUILTIN + 1), Some(Choice::Set(Wallpaper::Builtin("rain"))));
        assert_eq!(menu.resolve(FILE), None);
        assert_eq!(menu.resolve(SCREEN + PER_SCREEN + 1), Some(Choice::SetOn(1, Wallpaper::Builtin("rain"))));
        assert_eq!(menu.resolve(SCREEN + 100), None);
        assert_eq!(menu.resolve(0), None);
        assert_eq!(menu.resolve(PLAYLIST + 2), Some(Choice::PlaylistEvery(15)));
        assert_eq!(menu.resolve(PLAYLIST + 6), None);
        assert_eq!(menu.resolve(SHUFFLE), Some(Choice::ToggleShuffle));
        assert_eq!(menu.resolve(MOUSE + 3), Some(Choice::Mouse(Mouse::Trail)));
        assert_eq!(menu.resolve(MOUSE + 7), None);
        assert_eq!(menu.resolve(MOUSE_COLOR), Some(Choice::MouseColor(None)));
        assert_eq!(menu.resolve(EFFECT_COLOR + 1), Some(Choice::EffectColor(Some(0xff3b30))));
        assert_eq!(menu.resolve(EFFECT_COLOR + 9), None);
    }
}
