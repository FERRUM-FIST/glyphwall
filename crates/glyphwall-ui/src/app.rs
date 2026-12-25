//! The window's state and frame: header, page, messages.

use crate::create::DeckTab;
use crate::engine::{Engine, Frame, News};
use crate::library::Filter;
use crate::link::{Daemon, Link, Order};
use crate::looks::{looks, Framing, Screen, Style};
use crate::motion;
use crate::settings::{Section, Shortcut};
use crate::theme::{self, Icon, Key};
use eframe::egui::{self, *};
use glyphwall_convert::{Clip, Error};
use glyphwall_core::config::{Paths, Wallpaper};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};
use crate::editor::Editor;
use crate::library::Gallery;
use crate::online::GetMore;
use crate::search::Search;
use crate::workshop::Workshop;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Create,
    Library,
    Editor,
    Settings,
}

impl Page {
    pub const ALL: [(Page, Icon, &'static str); 4] = [
        (Page::Library, Icon::Tiles, "Library"),
        (Page::Create, Icon::Letter, "Create"),
        (Page::Editor, Icon::Plus, "Editor"),
        (Page::Settings, Icon::Sliders, "Settings"),
    ];
}

/// The picture being worked on. Without a path it exists only in memory.
#[derive(Default)]
pub struct Source {
    pub name: String,
    pub path: Option<PathBuf>,
    pub clip: Option<Arc<Clip>>,
    /// Seconds, for videos and animations.
    pub length: Option<f64>,
}

pub struct Loading {
    pub source: Source,
    pub stop: Arc<AtomicBool>,
    pub done: Receiver<Result<Clip, Error>>,
}

/// A wallpaper being written.
pub struct Job {
    pub name: String,
    /// A file is copied as it is; nothing is drawn.
    pub copying: bool,
    pub then_set: bool,
    pub start: f64,
    pub total: Option<f64>,
    pub frames: Arc<AtomicU64>,
    pub millis: Arc<AtomicU64>,
    pub stop: Arc<AtomicBool>,
    pub done: Receiver<Result<PathBuf, Error>>,
}

/// The small picture of a wallpaper in the library.
pub enum Card {
    Asked,
    Ready(TextureHandle),
    Broken(String),
}

struct Message {
    text: String,
    error: bool,
    until: Option<Instant>,
    /// The window's clock when it was dismissed; it fades out from then.
    leaving: Option<f64>,
}

pub struct App {
    pub ctx: Context,
    pub paths: Paths,
    pub link: Link,
    pub engine: Engine,
    pub page: Page,
    pub screen: Screen,
    /// Id of the screen that gets the next wallpaper; `None`: all of them.
    pub target: Option<String>,
    pub logo: TextureHandle,

    pub source: Source,
    pub loading: Option<Loading>,
    pub picking: Option<Receiver<Option<PathBuf>>>,
    pub style: Style,
    pub look: usize,
    pub framing: Framing,
    /// The framing the current clip was read with.
    pub read_with: Framing,
    pub name: String,
    pub job: Option<Job>,

    pub preview: Option<TextureHandle>,
    /// Why there is no preview.
    pub problem: Option<String>,
    pub frame: usize,
    pub playing: bool,
    pub actual_size: bool,
    pub pan: Vec2,
    pub looks: Vec<Option<TextureHandle>>,

    pub cards: HashMap<Wallpaper, Card>,
    pub removing: Option<PathBuf>,
    pub editor: Editor,
    pub gallery: Gallery,
    pub recording: Option<Shortcut>,
    pub section: Section,
    /// What is being typed into the list of programs to rest behind.
    pub new_app: String,
    pub deck_tab: DeckTab,
    pub filter: Filter,
    /// The Wallpaper Engine list, while it is open.
    pub workshop: Option<Workshop>,
    pub get_more: Option<GetMore>,
    pub search: Option<Search>,
    /// The picture or video to be drawn in letters as soon as it has been read.
    pub convert: Option<PathBuf>,
    message: Option<Message>,
    /// The page on show and the window's clock when it came.
    pub arrived: (Page, f64),
    backdrop: theme::Backdrop,
    /// What the engine was last told.
    rate: f32,
    moving: bool,
}

impl App {
    pub fn new(ctx: &Context, paths: Paths, daemon: Box<dyn Daemon>, screen: Screen, animations: bool) -> Self {
        theme::install(ctx, animations);
        let repaint = || {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        const LOGO: usize = 90;
        let logo = ColorImage::from_rgba_unmultiplied([LOGO; 2], &glyphwall_core::logo::rgba(LOGO, true));
        let mut app = Self {
            ctx: ctx.clone(),
            target: None,
            logo: ctx.load_texture("logo", logo, theme::SMOOTH),
            link: Link::start(paths.clone(), daemon, repaint()),
            engine: Engine::start(repaint()),
            paths,
            page: Page::Create,
            screen,
            source: Source::default(),
            loading: None,
            picking: None,
            style: looks()[0].1.clone(),
            look: 0,
            framing: Framing::default(),
            read_with: Framing::default(),
            name: String::new(),
            job: None,
            preview: None,
            problem: None,
            frame: 0,
            playing: true,
            actual_size: false,
            pan: Vec2::ZERO,
            looks: vec![None; looks().len()],
            cards: HashMap::new(),
            removing: None,
            editor: Editor::default(),
            gallery: Gallery::default(),
            recording: None,
            section: Section::General,
            new_app: String::new(),
            deck_tab: DeckTab::Style,
            filter: Filter::All,
            workshop: None,
            get_more: None,
            search: None,
            convert: None,
            message: None,
            arrived: (Page::Create, 0.0),
            backdrop: Default::default(),
            rate: 24.0,
            moving: true,
        };
        app.load_sample();
        app
    }

    pub fn say(&mut self, result: Result<String, String>) {
        let (text, error) = match result {
            Ok(text) => (text, false),
            Err(text) => (text, true),
        };
        // Problems stay until they are dismissed.
        let until = (!error).then(|| Instant::now() + Duration::from_secs(5));
        self.message = Some(Message { text, error, until, leaving: None });
    }

    /// Everything that is not drawing; also runs while the window is hidden.
    pub fn update(&mut self, ctx: &Context) {
        let (visible, focused) = ctx.input(|i| {
            let v = i.viewport();
            (v.visible().unwrap_or(true), v.focused.unwrap_or(true))
        });
        // The preview rests with the window and slows down behind others.
        let rate = match (visible && self.page == Page::Create, visible, focused) {
            (true, _, true) => 24.0,
            (_, true, _) => 8.0,
            _ => 0.0,
        };
        if self.rate != rate {
            self.rate = rate;
            self.engine.rate(rate);
        }
        let moving = self.playing && self.page == Page::Create;
        if self.moving != moving {
            self.moving = moving;
            self.engine.play(moving);
        }
        self.link.set_visible(visible);

        if let Some(Frame { image, index }) = self.engine.frame() {
            self.frame = index;
            self.backdrop.follow(ctx, &image);
            match &mut self.preview {
                Some(texture) => texture.set(image, theme::SMOOTH),
                None => self.preview = Some(ctx.load_texture("preview", image, theme::SMOOTH)),
            }
        }
        while let Ok(news) = self.engine.news.try_recv() {
            match news {
                News::Look(i, image) => {
                    self.looks[i] = Some(ctx.load_texture(format!("look {i}"), image, theme::SMOOTH));
                }
                News::Card(wallpaper, image) => {
                    let card = match image {
                        Ok(image) => {
                            Card::Ready(ctx.load_texture(wallpaper.to_string(), image, theme::SMOOTH))
                        }
                        Err(e) => Card::Broken(e),
                    };
                    self.cards.insert(wallpaper, card);
                }
                News::Failed(problem) => self.problem = Some(problem),
            }
        }
        while let Ok(note) = self.link.notes.try_recv() {
            self.say(note);
        }
        self.collect_create();
        if self.message.as_ref().is_some_and(|m| m.until.is_some_and(|t| t <= Instant::now())) {
            self.dismiss();
        }

        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(path) = dropped {
            self.receive(path);
        }
    }

    /// A file dropped on the window: a finished wallpaper is used at once, anything else is opened.
    pub fn receive(&mut self, path: PathBuf) {
        let description = path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("project.json"));
        if path.is_dir() || description {
            self.page = Page::Library;
            let folder = if description { path.parent().map(PathBuf::from).unwrap_or(path) } else { path };
            self.add_folder(&folder);
        } else if path.extension().is_some_and(|e| {
            e.eq_ignore_ascii_case("gwall") || e.eq_ignore_ascii_case(glyphwall_core::design::EXTENSION)
        }) {
            self.link.order(Order::Set(Wallpaper::File(path), self.target.clone()));
            self.page = Page::Library;
        } else {
            self.page = Page::Create;
            self.open(path);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let now = self.link.snapshot();
        if self.target.as_ref().is_some_and(|t| now.screens.len() < 2 || now.screens.iter().all(|s| s.0 != *t)) {
            // Unplugged.
            self.target = None;
        }
        self.backdrop.paint(ui);
        self.top_bar(ui, &now);
        if self.arrived.0 != self.page {
            self.arrived = (self.page, ui.input(|i| i.time));
        }
        // The new page fades in under the bar, which stays.
        ui.multiply_opacity(motion::arrival(ui.ctx(), self.arrived.1, 0.0));
        match self.page {
            Page::Create => self.create_page(ui, &now),
            Page::Library => self.library_page(ui, &now),
            Page::Settings => self.settings_page(ui, &now),
            Page::Editor => self.editor_page(ui),
        }
        if self.message.is_some() {
            self.toast(ui.ctx());
        }
        if ui.input(|i| !i.raw.hovered_files.is_empty()) {
            let painter = ui.ctx().layer_painter(LayerId::new(Order_::Foreground, Id::unique("drop")));
            let all = ui.ctx().content_rect();
            painter.rect_filled(all, 0.0, Color32::from_black_alpha(215));
            let font = FontId::proportional(26.0);
            painter.text(all.center(), Align2::CENTER_CENTER, "Let go to open it", font, Color32::WHITE);
        }
        self.keyboard(ui.ctx());
    }

    /// Which screen gets the wallpaper; nothing at all with a single screen.
    pub fn screen_chooser(&mut self, ui: &mut Ui) {
        let screens = self.link.snapshot().screens;
        if screens.len() < 2 {
            return;
        }
        let names: Vec<String> = (1..=screens.len()).map(|n| format!("Screen {n}")).collect();
        let mut options = vec![(None, "All")];
        options.extend(names.iter().enumerate().map(|(i, n)| (Some(i), n.as_str())));
        let mut chosen = screens.iter().position(|s| Some(&s.0) == self.target.as_ref());
        ui.label("Wallpaper for").on_hover_text("Screens are counted from left to right");
        if theme::choice(ui, "Wallpaper for", &mut chosen, &options) {
            self.target = chosen.map(|i| screens[i].0.clone());
        }
    }

    /// Starts the message on its way out.
    fn dismiss(&mut self) {
        if !motion::on(&self.ctx) {
            self.message = None;
        } else if let Some(message) = &mut self.message {
            message.until = None;
            message.leaving.get_or_insert(self.ctx.input(|i| i.time));
        }
    }

    /// Floats at the top, so the page under it never jumps.
    fn toast(&mut self, ctx: &Context) {
        let Some(message) = &self.message else { return };
        let shown = motion::toward(ctx, Id::unique("toast"), message.leaving.is_none(), motion::ARRIVE);
        if message.leaving.is_some() && shown <= 0.0 {
            self.message = None;
            return;
        }
        let fill = if message.error { theme::SIGNAL_DEEP } else { theme::SOLID };
        let frame = theme::pane().fill(fill).inner_margin(Margin { left: 20, right: 10, top: 8, bottom: 8 });
        let mut close = false;
        Area::new(Id::unique("message"))
            .order(Order_::Foreground)
            .anchor(Align2::CENTER_TOP, vec2(0.0, 20.0 - 10.0 * (1.0 - shown)))
            .show(ctx, |ui| {
                ui.multiply_opacity(shown);
                frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_max_width(560.0);
                        ui.add(Label::new(&message.text).wrap());
                        ui.add_space(8.0);
                        close = theme::key(ui, "Close", Key::Plain).clicked();
                    });
                });
            });
        if let Some(until) = message.until {
            ctx.request_repaint_after(until.saturating_duration_since(Instant::now()));
        }
        if close {
            self.dismiss();
        }
    }

    fn keyboard(&mut self, ctx: &Context) {
        if self.page != Page::Create || ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            self.playing = !self.playing;
        }
    }
}

use egui::Order as Order_;
