//! Uses the window the way a person does, without ever opening one: clicks and typing go in, the
//! accessibility tree and rendered pictures come out. The wallpaper program is a stand-in.
//!
//! `GLYPHWALL_SHOTS=folder` saves pictures of the pages.

use crate::app::{App, Card, Page};
use crate::link::Daemon;
use crate::looks::Screen;
use eframe::egui::{self, Event, Key, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use glyphwall_core::config::{Config, Paths, Wallpaper};
use glyphwall_core::{ColorMode, Reader, BUILTINS};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, Condvar, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};
use tempfile::TempDir;

#[derive(Default)]
struct World {
    running: bool,
    paused: bool,
    autostart: bool,
    /// Every command except "status".
    heard: Vec<String>,
    refuse: Option<&'static str>,
    screens: usize,
}

struct Fake(Arc<Mutex<World>>, Paths);

impl Daemon for Fake {
    fn request(&mut self, text: &str) -> io::Result<Option<String>> {
        let mut world = self.0.lock().unwrap();
        if !world.running {
            return Ok(None);
        }
        if text == "status" {
            let state = if world.paused { "Paused-User" } else { "Active" };
            return Ok(Some(format!(
                "state: {state}\nfps: 24.0\nfps_cap: 30\nprivate_bytes_mb: 58.1\nestimated_vram_mb: 26.0\n\
                 gpu: Test card\nhotkeys: pause Ctrl+Alt+Shift+P, next Ctrl+Alt+Shift+N"
            )));
        }
        world.heard.push(text.to_owned());
        if let Some(problem) = world.refuse {
            return Ok(Some(format!("error: {problem}")));
        }
        match text.split_once(' ').unwrap_or((text, "")) {
            ("toggle", _) => world.paused = !world.paused,
            ("stop", _) => world.running = false,
            ("set", name) => {
                let mut config = Config::load(&self.1.config()).0;
                config.put(Wallpaper::parse(name), None);
                config.save(&self.1.config())?;
            }
            ("set_on", place) => {
                let (screen, name) = place.split_once(' ').unwrap();
                let mut config = Config::load(&self.1.config()).0;
                config.put(Wallpaper::parse(name), Some(screen));
                config.save(&self.1.config())?;
            }
            _ => {}
        }
        Ok(Some("ok".into()))
    }

    fn start(&mut self) -> Result<(), String> {
        self.0.lock().unwrap().running = true;
        Ok(())
    }

    fn screens(&self) -> Vec<(String, (u32, u32))> {
        let count = self.0.lock().unwrap().screens.max(1);
        (0..count).map(|i| (format!("MON{i}#a&{i}"), (1920, 1080))).collect()
    }

    fn autostart(&self) -> bool {
        self.0.lock().unwrap().autostart
    }

    fn set_autostart(&mut self, on: bool) -> io::Result<()> {
        self.0.lock().unwrap().autostart = on;
        Ok(())
    }
}

/// Each window opens the GPU, so only a few exist at a time.
static SEATS: (Mutex<u32>, Condvar) = (Mutex::new(3), Condvar::new());

struct Seat;

impl Seat {
    fn take() -> Self {
        let free = SEATS.0.lock().unwrap_or_else(PoisonError::into_inner);
        *SEATS.1.wait_while(free, |n| *n == 0).unwrap_or_else(PoisonError::into_inner) -= 1;
        Seat
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        *SEATS.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        SEATS.1.notify_one();
    }
}

struct Bench {
    window: Harness<'static, Option<App>>,
    world: Arc<Mutex<World>>,
    paths: Paths,
    home: TempDir,
    _seat: Seat,
}

impl Bench {
    fn new(running: bool) -> Self {
        Self::sized(running, [1280.0, 820.0])
    }

    fn sized(running: bool, size: [f32; 2]) -> Self {
        let seat = Seat::take();
        let home = tempfile::tempdir().unwrap();
        let paths = Paths { root: home.path().join("data") };
        let world = Arc::new(Mutex::new(World { running, ..Default::default() }));
        let (daemon, folder) = (Fake(world.clone(), paths.clone()), paths.clone());
        let mut daemon = Some(daemon);
        let mut builder = Harness::builder().with_size(size).with_max_steps(2);
        if std::env::var_os("GLYPHWALL_SHOTS").is_some() {
            builder = builder.wgpu();
        }
        let window = builder.build_ui_state(
            move |ui, app: &mut Option<App>| {
                if let Some(daemon) = daemon.take() {
                    let screen = Screen { size: (1920, 1080), scale: 1.0 };
                    *app = Some(App::new(ui.ctx(), folder.clone(), Box::new(daemon), screen, false));
                    // Fonts arrive with the next pass.
                    return;
                }
                if let Some(app) = app {
                    app.update(ui.ctx());
                    app.ui(ui);
                }
            },
            None,
        );
        let mut bench = Self { window, world, paths, home, _seat: seat };
        bench.until("the first picture", |a| a.preview.is_some() && a.looks.iter().all(Option::is_some));
        bench
    }

    fn app(&mut self) -> &mut App {
        self.window.state_mut().as_mut().unwrap()
    }

    fn steps(&mut self, n: usize) {
        self.window.run_steps(n);
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.steps(1);
            if self.window.state_mut().as_mut().is_some_and(&mut done) {
                // One more pass, so the tree shows what the state says.
                return self.steps(1);
            }
            if let Some(problem) = self.window.state().as_ref().and_then(|a| a.problem.clone()) {
                panic!("waiting for {what}: {problem}");
            }
            if Instant::now() > deadline {
                let a = self.app();
                let looks: Vec<bool> = a.looks.iter().map(Option::is_some).collect();
                panic!(
                    "still waiting for {what}: preview {}, looks {looks:?}, loading {}, clip {}, visible {:?}",
                    a.preview.is_some(),
                    a.loading.is_some(),
                    a.source.clip.is_some(),
                    a.ctx.input(|i| i.viewport().visible()),
                );
            }
            sleep(Duration::from_millis(5));
        }
    }

    fn click(&mut self, label: &str) {
        // Like a person would: bring it into view first.
        self.window.get_by_label(label).scroll_to_me();
        self.steps(4);
        self.window.get_by_label(label).click();
        self.steps(3);
    }

    fn sees(&self, text: &str) -> bool {
        self.window.query_all_by_label_contains(text).next().is_some()
    }

    fn heard(&self, command: &str) -> bool {
        self.world.lock().unwrap().heard.iter().any(|h| h == command)
    }

    fn config(&self) -> Config {
        Config::load(&self.paths.config()).0
    }

    fn picture(&self, name: &str, frames: u32) -> std::path::PathBuf {
        let path = self.home.path().join(name);
        let draw = |i: u32| {
            image::RgbaImage::from_fn(320, 180, |x, y| {
                let lit = (x as i32 - 60 - 20 * i as i32).abs() < 40 && (y as i32 - 90).abs() < 50;
                image::Rgba(if lit { [240, 120, 40, 255] } else { [10, 20, 60, 255] })
            })
        };
        if frames == 1 {
            draw(0).save(&path).unwrap();
        } else {
            let file = std::fs::File::create(&path).unwrap();
            let mut encoder = image::codecs::gif::GifEncoder::new(file);
            for i in 0..frames {
                let delay = image::Delay::from_numer_denom_ms(100, 1);
                encoder.encode_frame(image::Frame::from_parts(draw(i), 0, 0, delay)).unwrap();
            }
        }
        path
    }

    fn shot(&mut self, name: &str) {
        if let Some(folder) = std::env::var_os("GLYPHWALL_SHOTS") {
            self.steps(2);
            let folder = Path::new(&folder);
            std::fs::create_dir_all(folder).unwrap();
            self.window.render().unwrap().save(folder.join(format!("{name}.png"))).unwrap();
        }
    }
}

#[test]
fn a_dropped_picture_ends_up_on_the_desktop() {
    let mut b = Bench::new(false);
    b.shot("create");
    let picture = b.picture("sunset.png", 1);
    b.app().receive(picture);
    b.until("the picture", |a| a.loading.is_none() && a.source.name == "sunset.png" && a.preview.is_some());
    assert_eq!(b.app().name, "sunset");
    b.until("the looks", |a| a.looks.iter().all(Option::is_some));
    b.click("Look: Phosphor");
    assert!(!b.app().style.picture_colors);
    b.shot("picture");

    assert!(b.sees("Wallpaper is off"));
    b.click("Set as wallpaper");
    b.until("the wallpaper", |a| a.link.snapshot().running && a.job.is_none());
    let file = b.paths.library().join("sunset.gwall");
    let reader = Reader::open(&file).unwrap();
    assert_eq!((reader.header().frame_count, reader.header().color), (1, ColorMode::Tinted));
    assert_eq!(b.config().wallpaper, Wallpaper::File(file));
    b.until("the message", |_| true);
    assert!(b.sees("sunset is on your desktop."));
}

#[test]
fn an_animation_is_saved_under_its_new_name_and_can_be_scrubbed() {
    let mut b = Bench::new(true);
    let picture = b.picture("walk.gif", 6);
    b.app().receive(picture);
    b.until("the animation", |a| a.source.name == "walk.gif" && a.source.clip.as_ref().unwrap().len() == 6);
    b.click("Stop");
    assert!(!b.app().playing);
    b.window.get_by_label("Position").set_value_accesskit(4.0);
    b.steps(3);
    assert_eq!(b.app().frame, 4);

    b.window.get_by_label("Name").click();
    b.steps(2);
    b.window.key_press_modifiers(Modifiers::COMMAND, Key::A);
    b.window.event(Event::Text("My: walk".into()));
    b.steps(3);
    b.click("Save to library only");
    b.until("the file", |a| a.job.is_none());
    let file = b.paths.library().join("My_ walk.gwall");
    assert_eq!(Reader::open(&file).unwrap().header().frame_count, 6);
    assert!(b.sees("My_ walk is in your library."));
    assert!(!b.world.lock().unwrap().heard.iter().any(|h| h.starts_with("set")));
}

#[test]
fn the_preview_follows_every_control() {
    let mut b = Bench::new(true);
    b.click("Stop");
    b.steps(5);
    let mut settings = b.app().style.clone();
    for (label, value) in [
        ("Character size", 22.0),
        ("Vividness", 0.5),
        ("Brightness", 0.6),
        ("Contrast", 1.9),
        ("Glow", 0.2),
        ("Follow outlines", 0.1),
    ] {
        if label == "Brightness" {
            b.click("Panel: Adjust");
        }
        b.window.get_all_by_role_and_label(egui::accesskit::Role::Slider, label).next().unwrap().set_value_accesskit(value);
        b.steps(3);
        assert_ne!(b.app().style, settings, "{label} does nothing");
        settings = b.app().style.clone();
    }
    assert_eq!(settings.size, 22);
    for label in ["Swap light and dark", "Colour of the letters: One colour", "Letters: Amber", "Background: Plum"] {
        if label.starts_with("Colour") {
            b.click("Panel: Style");
        }
        b.click(label);
        assert_ne!(b.app().style, settings, "{label} does nothing");
        settings = b.app().style.clone();
    }
    assert!(b.sees("Type case, edited") || b.app().look == 0);
    b.click("Undo my changes to this look");
    assert_eq!(b.app().style, crate::looks::looks()[0].1);
    // An empty set of own characters is explained, not drawn.
    b.app().style.set = crate::looks::Set::Own;
    b.app().restyle();
    let deadline = Instant::now() + Duration::from_secs(20);
    while b.app().problem.is_none() {
        assert!(Instant::now() < deadline);
        b.steps(1);
        sleep(Duration::from_millis(5));
    }
    b.app().style.own = "hi".into();
    b.app().restyle();
    b.app().engine.frame();
    b.until("a new picture", |a| a.problem.is_none());
}

#[test]
fn broken_files_are_explained_and_change_nothing() {
    let mut b = Bench::new(true);
    let path = b.home.path().join("broken.mp4");
    std::fs::write(&path, b"this is not a video").unwrap();
    b.app().receive(path);
    b.until("the message", |a| a.loading.is_none());
    assert!(b.sees("broken.mp4 could not be opened."));
    assert_eq!(b.app().source.name, crate::sample::NAME);
    b.click("Close");
    assert!(!b.sees("could not be opened"));
}

#[test]
fn the_library_sets_and_removes_wallpapers() {
    let mut b = Bench::new(true);
    b.app().name = "Planet".into();
    b.click("Save to library only");
    b.until("the file", |a| a.job.is_none() && !a.link.snapshot().files.is_empty());
    let damaged = b.paths.library().join("damaged.gwall");
    std::fs::write(&damaged, b"nonsense").unwrap();
    b.until("both files", |a| a.link.snapshot().files.len() == 2);
    b.click("Library");
    // Only what is in view gets drawn, so look at everything once.
    b.steps(3);
    for (_, name) in BUILTINS.iter().step_by(3).chain(BUILTINS.last()) {
        b.window.get_by_label(&format!("Put {name} on the desktop")).scroll_to_me();
        b.steps(3);
    }
    b.until("the cards", |a| a.cards.len() == BUILTINS.len() + 2 && !a.cards.values().any(|c| matches!(c, Card::Asked)));
    let broken = Wallpaper::File(damaged);
    assert!(matches!(b.app().cards[&broken], Card::Broken(_)));
    assert!(matches!(b.app().cards[&Wallpaper::Builtin("rain")], Card::Ready(_)));
    b.shot("library-end");
    b.window.get_by_label("Put Planet on the desktop").scroll_to_me();
    b.steps(6);
    b.shot("library");
    b.click("Get more");
    b.steps(4);
    assert!(b.sees("Open MoeWalls") && b.sees("Open DesktopHut"));
    b.shot("get-more");
    b.click("Done");
    b.steps(4);
    assert!(b.app().get_more.is_none());

    b.click("Put Matrix Rain on the desktop");
    b.until("the switch", |a| a.link.snapshot().config.wallpaper == Wallpaper::Builtin("rain"));
    assert!(b.heard("set rain"));
    b.click("Put Planet on the desktop");
    let planet = b.paths.library().join("Planet.gwall");
    b.until("the switch", |a| matches!(a.link.snapshot().config.wallpaper, Wallpaper::File(_)));
    assert!(b.heard(&format!("set {}", planet.display())));

    // Asking first, and keeping it.
    b.app().removing = Some(planet.clone());
    b.steps(3);
    assert!(b.sees("Remove Planet?"));
    b.shot("remove");
    b.click("Keep it");
    assert!(!b.sees("Remove Planet?") && planet.exists());
}

#[test]
fn every_screen_can_have_its_own_wallpaper() {
    let mut b = Bench::new(true);
    assert!(!b.sees("Wallpaper for"), "nothing to choose with one screen");
    b.world.lock().unwrap().screens = 2;
    b.until("the second screen", |a| a.link.snapshot().screens.len() == 2);
    b.steps(2);
    b.shot("screens-create");
    b.click("Library");
    b.click("Wallpaper for: Screen 2");
    b.click("Put Campfire on the desktop");
    b.until("the switch", |a| a.link.snapshot().shown().len() == 2);
    assert!(b.heard("set_on MON1#a&1 fire"));
    let fire = Wallpaper::Builtin("fire");
    let now = b.app().link.snapshot();
    assert!(now.uses(&fire) && now.shows(&fire, Some("MON1#a&1")) && !now.shows(&fire, None));
    assert!(b.sees("Starfield and Campfire are moving"));
    b.until("the cards", |a| !a.cards.values().any(|c| matches!(c, Card::Asked)));
    b.shot("screens");

    b.click("Wallpaper for: All");
    b.click("Put Galaxy on the desktop");
    b.until("one for all", |a| a.link.snapshot().shows(&Wallpaper::Builtin("galaxy"), None));
    assert!(b.heard("set galaxy") && b.config().screens.is_empty());

    // The chosen screen is unplugged.
    b.click("Wallpaper for: Screen 2");
    b.world.lock().unwrap().screens = 1;
    b.until("the missing screen", |a| a.target.is_none());
}

#[test]
fn settings_reach_the_file_and_the_wallpaper() {
    let mut b = Bench::new(true);
    b.click("Settings");
    b.shot("settings");
    b.click("Highest frame rate: 60");
    b.click("Start with Windows");
    b.click("Wallpapers");
    b.click("Character size: L");
    b.click("Drawn with: Dots and katakana");
    b.click("Colours: One colour");
    b.shot("settings-wallpapers");
    b.click("Pausing");
    b.click("While windows cover the desktop");
    b.click("While something else plays sound");
    b.shot("settings-pausing");
    b.click("Playlist");
    b.click("Change every: 15 min");
    b.click("Shuffle");
    b.shot("settings-playlist");
    b.click("Mouse effects");
    b.click("Mouse colour: One colour");
    b.click("Break apart");
    b.click("Effect colour: One colour");
    b.shot("settings-colours");
    let world = b.world.clone();
    b.until("the settings", |_| world.lock().unwrap().autostart);
    let c = b.config();
    assert_eq!((c.fps, c.cell_px, c.letters, c.rules.occluded), (60, 20, false, false));
    assert_eq!((c.mouse_color, c.effect_color), (Some(0x40e0ff), Some(0xff3b30)));
    assert!(c.tint.is_some() && b.heard("reload"));
    assert_eq!((c.playlist_minutes, c.playlist_shuffle, c.pause_sound), (15, true, true));

    b.click("Shortcuts");
    b.click("Ctrl+Alt+Shift+N");
    let modifiers = Modifiers { ctrl: true, command: true, alt: true, ..Default::default() };
    b.window.key_press_modifiers(modifiers, Key::G);
    b.steps(3);
    let paths = b.paths.clone();
    let next = move || Config::load(&paths.config()).0.hotkey_next.map(|h| h.to_string());
    b.until("the shortcut", |_| next().as_deref() == Some("Ctrl+Alt+G"));

    b.world.lock().unwrap().refuse = Some("config.ini line 3: ignored \"letters = true\"");
    b.click("General");
    b.click("Highest frame rate: 24");
    b.until("the refusal", |a| a.link.snapshot().config.fps == 24);
    sleep(Duration::from_millis(100));
    b.steps(3);
    assert!(b.sees("older version"));
}

#[test]
fn the_header_controls_the_wallpaper() {
    let mut b = Bench::new(true);
    assert!(b.sees("Starfield is moving"));
    b.click("Pause");
    b.until("the pause", |a| a.link.snapshot().user_paused());
    b.click("Continue");
    b.click("Next");
    b.click("Turn off");
    b.until("the end", |a| !a.link.snapshot().running);
    assert!(b.heard("next") && b.heard("stop"));
    b.click("Start");
    b.until("the start", |a| a.link.snapshot().running);
}

#[test]
fn nothing_is_cut_off_in_the_smallest_window() {
    let mut b = Bench::sized(true, [1000.0, 640.0]);
    for (page, _, label) in Page::ALL {
        b.app().page = page;
        b.steps(4);
        b.shot(&format!("small-{label}"));
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 640.0));
        for label in ["Create", "Library", "Settings"] {
            let tab = b.window.get_by_role_and_label(egui::accesskit::Role::Tab, label);
            assert!(window.contains_rect(tab.rect()), "{label}");
        }
        for label in ["Pause", "Next", "Turn off", "Donate"] {
            assert!(window.contains_rect(b.window.get_by_label(label).rect()), "{label}");
        }
    }
    b.app().page = Page::Create;
    b.steps(3);
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 640.0));
    for label in ["Set as wallpaper", "Save to library only", "Open picture or video", "Stop"] {
        assert!(window.contains_rect(b.window.get_by_label(label).rect()), "{label}");
    }
}

#[test]
fn the_editor_previews_saves_and_reopens_a_scene() {
    let mut b = Bench::new(true);
    let picture = b.home.path().join("Hills.png");
    image::RgbaImage::from_pixel(320, 180, image::Rgba([40, 90, 160, 255])).save(&picture).unwrap();
    b.click("Editor");
    assert!(b.sees("Save and set") && b.sees("Showroom"));
    b.click("Snowfall");
    b.steps(2);
    assert!(b.app().editor.design.snow > 0.0);
    b.click("Undo");
    assert_eq!(b.app().editor.design.snow, 0.0);
    b.click("Redo");
    assert!(b.app().editor.design.snow > 0.0);
    for tab in ["Image", "Light", "Air", "Mouse", "Text"] {
        b.click(&format!("Section: {tab}"));
    }
    assert!(b.sees("Lettering"));
    b.app().edit(&picture);
    b.app().editor.design.clock = glyphwall_core::design::Spot::Center;
    b.app().editor.tab = crate::editor::Tab::Looks;
    b.steps(4);
    b.shot("editor");
    let scene = b.app().save_scene().unwrap();
    assert_eq!(scene, b.app().paths.library().join("Hills.gscene"));
    // Saving again changes the same wallpaper.
    b.app().editor.design.dust = 0.7;
    assert_eq!(b.app().save_scene().unwrap(), scene);
    b.app().edit(&scene);
    assert_eq!(b.app().editor.design.dust, 0.7);

    // A wallpaper shown as it is can be converted to ASCII in one step.
    b.app().letters_from(&scene);
    assert!(b.app().page == Page::Create);
    let letters = b.app().paths.library().join("Hills.gwall");
    b.until("the letters", |a| a.loading.is_none() && a.job.is_none() && a.convert.is_none());
    assert!(letters.exists() && b.app().source.path.as_ref().is_some_and(|p| p.ends_with("Hills.png")));
}

#[test]
fn the_wallpaper_engine_list_opens_and_closes() {
    let mut b = Bench::new(true);
    b.click("Library");
    b.click("Wallpaper Engine");
    assert!(b.sees("Add a folder") && b.sees("Get more in the Workshop"));
    b.click("Close");
    assert!(!b.sees("Add a folder"));

    // A dropped folder lists what is in it.
    let folder = b.home.path().join("kept");
    std::fs::create_dir_all(&folder).unwrap();
    image::RgbaImage::from_pixel(64, 36, image::Rgba([40, 160, 220, 255])).save(folder.join("Hills.png")).unwrap();
    b.app().receive(folder);
    b.until("the preview", |a| a.cards.keys().any(|w| w.name() == "Hills") && !a.cards.values().any(|c| matches!(c, Card::Asked)));
    assert!(b.sees("Install: Hills") && b.sees("Forget added folders"));
    b.shot("workshop");
}
