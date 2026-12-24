//! Turn a picture, GIF or video into letters.

use crate::app::{App, Job, Loading, Page, Source};
use crate::bundle;
use crate::engine::LOOK_SIZE;
use crate::link::{Order, Snapshot};
use crate::looks::{looks, preview_options, Framing, Rgb, Set, Style};
use crate::sample;
use crate::settings::note;
use crate::theme::{self, Icon, Key};
use eframe::egui::*;
use glyphwall_convert::{bake_while, Clip, Error, Options, Progress, FITS};
use glyphwall_core::config::{Plain, Wallpaper};
use glyphwall_core::Effect;
use glyphwall_win::{shell, tray};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::thread;

/// Frames kept for the preview: a few seconds, about 70 MB at most.
const CLIP_FRAMES: usize = 48;
const FILTER: &str = "Pictures and videos\0\
    *.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp;*.mp4;*.m4v;*.mov;*.mkv;*.webm;*.avi;*.wmv;*.zip\0\
    All files\0*.*\0\0";

pub const INKS: [(Rgb, &str); 6] = [
    ([72, 255, 130], "Phosphor green"),
    ([255, 176, 32], "Amber"),
    ([255, 255, 255], "White"),
    ([90, 210, 255], "Sky"),
    ([255, 105, 150], "Pink"),
    ([28, 26, 24], "Ink"),
];
const PAPERS: [(Rgb, &str); 6] = [
    ([0, 0, 0], "Black"),
    ([2, 12, 6], "Dark green"),
    ([16, 8, 0], "Dark amber"),
    ([12, 40, 92], "Blueprint"),
    ([46, 16, 44], "Plum"),
    ([240, 234, 220], "Paper"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DeckTab {
    Style,
    Adjust,
    Motion,
}

impl App {
    pub fn create_page(&mut self, ui: &mut Ui, now: &Snapshot) {
        let deck = theme::pane().outer_margin(12);
        Panel::right("deck").exact_size(336.0).resizable(false).show_separator_line(false).frame(deck).show(ui, |ui| self.deck(ui, now));
        let rack = theme::pane()
            .outer_margin(Margin { left: 12, right: 0, top: 0, bottom: 12 })
            .inner_margin(Margin { left: 14, right: 8, top: 8, bottom: 6 });
        Panel::bottom("rack")
            .exact_size(166.0)
            .show_separator_line(false)
            .frame(rack)
            .show(ui, |ui| self.rack(ui));
        let stage = Frame::new().inner_margin(Margin { left: 12, right: 0, top: 18, bottom: 4 });
        CentralPanel::default().frame(stage).show(ui, |ui| self.stage(ui));
    }

    // ---- the screen -----------------------------------------------------------------------------

    fn stage(&mut self, ui: &mut Ui) {
        let about = self.source.name.clone();
        theme::title(ui, "Create", &about, |ui| {
            if theme::icon_key(ui, Icon::Plus, "Open picture or video").clicked() {
                self.pick_file();
            }
        });
        ui.add_space(4.0);
        ui.allocate_ui(vec2(250.0, 40.0), |ui| {
            theme::choice(ui, "Zoom", &mut self.actual_size, &[(false, "Whole screen"), (true, "Real size")]);
        });
        ui.add_space(4.0);
        let transport = 40.0;
        let space = ui.available_size() - vec2(0.0, transport + 8.0);
        let (area, _) = ui.allocate_exact_size(space.max(vec2(160.0, 90.0)), Sense::hover());
        self.screen_view(ui, area);
        self.transport(ui);
    }

    fn screen_view(&mut self, ui: &mut Ui, area: Rect) {
        let (w, h) = (self.screen.size.0 as f32, self.screen.size.1 as f32);
        const BEZEL: f32 = 8.0;
        let room = area.size() - Vec2::splat(2.0 * BEZEL);
        let zoom = (room.x / w).min(room.y / h);
        let glass = Rect::from_center_size(area.center(), vec2(w, h) * zoom);
        let painter = ui.painter();
        theme::glass(painter, glass.expand(BEZEL), 16, theme::PANEL);
        painter.rect_filled(glass, 8.0, theme::SCREEN);
        if let Some(texture) = &self.preview {
            if self.actual_size {
                // One screen pixel per wallpaper pixel; dragging moves the visible part.
                let hand = ui.interact(glass, Id::unique("pan"), Sense::drag());
                let shown = glass.size() * ui.ctx().pixels_per_point() / vec2(w, h);
                let limit = ((Vec2::splat(1.0) - shown) / 2.0).max(Vec2::ZERO);
                self.pan = (self.pan - hand.drag_delta() / glass.size() * shown).clamp(-limit, limit);
                let uv = Rect::from_center_size(pos2(0.5, 0.5) + self.pan, shown.min(Vec2::splat(1.0)));
                painter.image(texture.id(), glass, uv, Color32::WHITE);
                hand.on_hover_cursor(CursorIcon::Grab);
            } else {
                theme::cover(ui, glass, texture, 8.0);
            }
        }
        let message = |text: &str, color: Color32| {
            let galley = painter.layout(text.to_owned(), theme::body(), color, glass.width() - 60.0);
            let plate = Rect::from_center_size(glass.center(), galley.size() + vec2(36.0, 24.0));
            painter.rect_filled(plate, 6.0, Color32::from_black_alpha(225));
            painter.galley(plate.min + vec2(18.0, 12.0), galley, color);
        };
        if let Some(loading) = &self.loading {
            message(&format!("Reading {}", loading.source.name), Color32::WHITE);
        } else if let Some(problem) = &self.problem {
            message(problem, theme::LAMP_WAIT);
        }
    }

    fn transport(&mut self, ui: &mut Ui) {
        let Some(clip) = self.source.clip.clone().filter(|c| c.len() > 1) else {
            ui.add_space(6.0);
            if self.source.clip.is_some() {
                note(ui, "A still picture. Once drawn it costs no power at all.");
            }
            return;
        };
        ui.horizontal(|ui| {
            let label = if self.playing { "Stop" } else { "Play" };
            if theme::sized_key(ui, label, Key::Plain, 64.0).clicked() {
                self.playing = !self.playing;
            }
            let clock = |us: u64| format!("{:.1}", us as f64 / 1e6);
            let mut frame = self.frame.min(clip.len() - 1);
            let text = format!("{} / {} s", clock(clip.end_us(frame)), clock(clip.length_us()));
            ui.label(RichText::new(text).font(theme::mono()));
            let part = (!clip.complete).then_some("The preview repeats the beginning; the wallpaper gets all of it.");
            ui.spacing_mut().slider_width = ui.available_width() - 4.0;
            ui.visuals_mut().selection.bg_fill = theme::FROST;
            let slider = Slider::new(&mut frame, 0..=clip.len() - 1).show_value(false).trailing_fill(true);
            let mut slider = ui.add(slider);
            slider.widget_info(|| WidgetInfo::slider(true, frame as f64, "Position"));
            if let Some(part) = part {
                slider = slider.on_hover_text(part);
            }
            if slider.changed() {
                self.playing = false;
                self.frame = frame;
                self.engine.seek(frame);
            }
        });
    }

    // ---- looks ----------------------------------------------------------------------------------

    fn rack(&mut self, ui: &mut Ui) {
        ui.label("Looks");
        ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (i, (name, style)) in looks().into_iter().enumerate() {
                    let size = vec2(LOOK_SIZE.0 as f32 / 2.0 + 8.0, LOOK_SIZE.1 as f32 / 2.0 + 34.0);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    let selected = self.look == i;
                    response.widget_info(|| {
                        WidgetInfo::selected(Role::RadioButton, true, selected, format!("Look: {name}"))
                    });
                    let (fill, text) =
                        if selected { (theme::FROST, theme::ON_FROST) } else { (theme::KEY, theme::INK) };
                    // A look rises a little to meet the pointer; only the painting moves.
                    let lift = crate::motion::toward(ui.ctx(), response.id, response.hovered(), crate::motion::QUICK);
                    let rect = rect.translate(vec2(0.0, -2.0 * lift));
                    let edge = theme::LINE.lerp_to_gamma(theme::FROST, lift);
                    let painter = ui.painter();
                    painter.rect(rect, 10.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
                    let glass = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(size.x - 8.0, size.y - 34.0));
                    painter.rect_filled(glass, 7.0, theme::SCREEN);
                    if let Some(Some(texture)) = self.looks.get(i) {
                        theme::cover(ui, glass, texture, 7.0);
                    }
                    let edited = selected && self.style != style;
                    let label = if edited { format!("{name}, edited") } else { name.to_owned() };
                    let middle = pos2(rect.center().x, (glass.bottom() + rect.bottom()) / 2.0);
                    painter.text(middle, Align2::CENTER_CENTER, label, FontId::proportional(14.0), text);
                    theme::focus_ring(ui, &response, rect);
                    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.look = i;
                        self.style = Style { own: self.style.own.clone(), ..style };
                        self.restyle();
                    }
                }
            });
        });
    }

    // ---- controls -------------------------------------------------------------------------------

    fn deck(&mut self, ui: &mut Ui, now: &Snapshot) {
        let foot = Frame::new().inner_margin(Margin::symmetric(18, 14));
        Panel::bottom("save").resizable(false).frame(foot).show(ui, |ui| self.save_controls(ui));
        let head = Frame::new().inner_margin(Margin { left: 14, right: 14, top: 14, bottom: 6 });
        Panel::top("deck tabs").resizable(false).show_separator_line(false).frame(head).show(ui, |ui| {
            let tabs = [(DeckTab::Style, "Style"), (DeckTab::Adjust, "Adjust"), (DeckTab::Motion, "Motion")];
            theme::choice(ui, "Panel", &mut self.deck_tab, &tabs);
        });
        CentralPanel::default().frame(Frame::new()).show(ui, |ui| {
            ScrollArea::vertical().id_salt(self.deck_tab as u8).auto_shrink(false).show(ui, |ui| {
                Frame::new().inner_margin(Margin { left: 18, right: 20, top: 8, bottom: 16 }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 7.0;
                    let before = self.style.clone();
                    match self.deck_tab {
                        DeckTab::Style => {
                            character_controls(ui, &mut self.style);
                            gap(ui);
                            color_controls(ui, &mut self.style);
                        }
                        DeckTab::Adjust => tone_controls(ui, &mut self.style),
                        DeckTab::Motion => {}
                    }
                    if self.style != before {
                        self.restyle();
                    }
                    if self.deck_tab == DeckTab::Motion {
                        self.motion_controls(ui, now);
                    } else {
                        gap(ui);
                        let original = &looks()[self.look].1;
                        ui.add_enabled_ui(self.style != *original, |ui| {
                            if theme::sized_key(ui, "Undo my changes to this look", Key::Plain, ui.available_width()).clicked() {
                                self.style = Style { own: self.style.own.clone(), ..original.clone() };
                                self.restyle();
                            }
                        });
                    }
                });
            });
        });
    }

    fn motion_controls(&mut self, ui: &mut Ui, now: &Snapshot) {
        self.framing_controls(ui);
        gap(ui);
        ui.label(RichText::new("Break apart and rebuild").size(17.0));
        note(ui, "Applies to every wallpaper on your desktop.");
        self.effect_settings(ui, &now.config);
        let effect = now.config.effect;
        ui.add_enabled_ui(effect != Effect::Off, |ui| {
            if theme::sized_key(ui, "Show it in the preview", Key::Plain, ui.available_width()).clicked() {
                self.engine.burst(effect, now.config.effect_color);
            }
        });
    }

    fn framing_controls(&mut self, ui: &mut Ui) {
        let before = self.framing;
        let mut settled = true;
        ui.label("Picture");
        theme::choice(ui, "Picture", &mut self.framing.fit, &FITS);
        let moving = self.source.clip.as_ref().is_some_and(|c| c.len() > 1);
        if moving {
            theme::heading(ui, "Frames per second", &self.framing.fps.to_string());
            let rates = [(10, "10"), (15, "15"), (24, "24"), (30, "30")];
            theme::choice(ui, "Frames per second", &mut self.framing.fps, &rates);
        }
        if let (true, Some(total)) = (moving && self.source.path.is_some(), self.source.length) {
            let shown = |s: f32| format!("{s:.1} s");
            let latest = (total as f32 - 0.5).max(0.0);
            let mut start = self.framing.start as f32;
            if latest > 0.0 && theme::slider(ui, "Start at", &mut start, 0.0..=latest, shown) {
                self.framing.start = start as f64;
            }
            let rest = (total - self.framing.start).max(0.5) as f32;
            let mut length = self.framing.length.map_or(rest, |l| (l as f32).min(rest));
            let label = |s: f32| if s >= rest - 0.05 { "to the end".into() } else { shown(s) };
            if rest > 0.5 && theme::slider(ui, "Length", &mut length, 0.5..=rest, label) {
                self.framing.length = (length < rest - 0.05).then_some(length as f64);
            }
            // Reading the clip again is slow; wait until the mouse is released.
            settled = !ui.input(|i| i.pointer.any_down());
        }
        if self.framing != before {
            self.restyle();
        }
        if settled {
            let clip = self.source.clip.as_ref();
            let refit = clip.is_some_and(|c| c.fitted) && self.framing.fit != self.read_with.fit;
            let other_part = self.framing.start != self.read_with.start;
            let other_rate = self.framing.fps.min(15) != self.read_with.fps.min(15);
            if self.source.path.is_some() && self.loading.is_none() && (refit || other_part || other_rate) {
                if let Some(path) = self.source.path.clone() {
                    self.read(path, self.framing);
                }
            }
        }
    }

    fn save_controls(&mut self, ui: &mut Ui) {
        ui.set_width(ui.available_width());
        if let Some(job) = &self.job {
            let frames = job.frames.load(Ordering::Relaxed);
            let secs = job.millis.load(Ordering::Relaxed) as f64 / 1000.0;
            let (doing, count) = match job.copying {
                true => ("Adding", String::new()),
                false => ("Drawing", format!("{frames} frames")),
            };
            theme::heading(ui, &format!("{doing} {}", job.name), &count);
            let mut bar = ProgressBar::new(0.0).animate(true).desired_height(10.0).fill(theme::FROST);
            if let Some(total) = job.total.filter(|t| *t > 0.0) {
                let share = ((secs - job.start) / total).clamp(0.0, 1.0) as f32;
                bar = ProgressBar::new(share).desired_height(10.0).fill(theme::FROST);
            }
            ui.add(bar);
            note(ui, "You can keep using this window meanwhile.");
            if theme::sized_key(ui, "Cancel", Key::Plain, ui.available_width()).clicked() {
                job.stop.store(true, Ordering::Relaxed);
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            return;
        }
        let label = ui.label("Name");
        let field = TextEdit::singleline(&mut self.name)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(10, 8))
            .char_limit(100);
        ui.add(field).labelled_by(label.id);
        let ready = self.source.clip.is_some() && self.loading.is_none() && self.problem.is_none();
        self.screen_chooser(ui);
        let original = self.source.path.clone().filter(|p| Plain::of(p).is_some());
        if let Some(file) = original {
            if theme::sized_key(ui, "Use as it is, no letters", Key::Plain, ui.available_width()).clicked() {
                self.use_as_is(file, self.name.clone());
            }
        }
        ui.add_enabled_ui(ready, |ui| {
            if theme::sized_key(ui, "Set as wallpaper", Key::Signal, ui.available_width()).clicked() {
                self.bake(true);
            }
            if theme::sized_key(ui, "Save to library only", Key::Plain, ui.available_width()).clicked() {
                self.bake(false);
            }
        });
    }

    // ---- work -----------------------------------------------------------------------------------

    fn options(&self) -> Options {
        self.style.options(&self.framing, self.screen)
    }

    /// Shows the current settings in the preview.
    pub fn restyle(&mut self) {
        self.problem = None;
        self.engine.style(self.options());
    }

    /// Small pictures of every look, drawn from the open file.
    fn draw_looks(&mut self) {
        let Some(clip) = self.source.clip.clone() else { return };
        let framing = Framing { fit: self.framing.fit, ..Default::default() };
        let options = looks().into_iter().map(|(_, style)| {
            // Characters are drawn larger than they would be at this scale, so they stay legible.
            let size = (style.size / 2).clamp(6, 11);
            let screen = crate::looks::Screen { size: LOOK_SIZE, scale: 1.0 };
            Style { size, ..style }.options(&framing, screen)
        });
        self.engine.looks(clip, options.collect());
    }

    fn pick_file(&mut self) {
        if self.picking.is_some() {
            return;
        }
        let (tell, picked) = channel();
        self.picking = Some(picked);
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let _ = tell.send(tray::pick_file("Open a picture, animation or video", FILTER, None));
            ctx.request_repaint();
        });
    }

    pub fn open(&mut self, path: PathBuf) {
        if bundle::is_bundle(&path) {
            self.add_bundle(path);
            return;
        }
        self.framing = Framing { fit: self.framing.fit, fps: self.framing.fps, ..Default::default() };
        self.read(path, self.framing);
    }

    /// Decodes the start of a file in the background.
    pub fn read(&mut self, path: PathBuf, framing: Framing) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let options = preview_options(&self.style.options(&framing, self.screen));
        self.read_with = framing;
        let source = Source { name, path: Some(path.clone()), clip: None, length: None };
        self.load(source, move |keep_going| Clip::open(&path, &options, CLIP_FRAMES, keep_going));
    }

    pub fn load_sample(&mut self) {
        let source = Source { name: sample::NAME.into(), path: None, clip: None, length: None };
        self.load(source, |_| Ok(sample::clip()));
    }

    fn load(
        &mut self,
        source: Source,
        read: impl FnOnce(&mut dyn FnMut() -> bool) -> Result<Clip, Error> + Send + 'static,
    ) {
        if let Some(before) = &self.loading {
            before.stop.store(true, Ordering::Relaxed);
        }
        let (tell, done) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.loading = Some(Loading { source, stop: stop.clone(), done });
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let _ = tell.send(read(&mut || !stop.load(Ordering::Relaxed)));
            ctx.request_repaint();
        });
    }

    /// Collects what the background threads have finished.
    pub fn collect_create(&mut self) {
        if let Some(picked) = self.picking.as_ref().and_then(|p| p.try_recv().ok()) {
            self.picking = None;
            if let Some(path) = picked {
                self.open(path);
            }
        }
        if let Some(result) = self.loading.as_ref().and_then(|l| l.done.try_recv().ok()) {
            if let Some(Loading { source, .. }) = self.loading.take() {
                match result {
                    Ok(clip) => {
                        let convert = self.convert.take().is_some_and(|p| source.path.as_ref() == Some(&p));
                        self.opened(source, clip);
                        if convert {
                            self.bake(true);
                        }
                    }
                    Err(Error::Cancelled) => {}
                    Err(e) => {
                        self.convert = None;
                        self.say(Err(format!("{} could not be opened. {e}", source.name)));
                    }
                }
            }
        }
        if let Some(result) = self.job.as_ref().and_then(|j| j.done.try_recv().ok()) {
            if let Some(job) = self.job.take() {
                match result {
                    Ok(path) if job.then_set => self.link.order(Order::Set(Wallpaper::File(path), self.target.clone())),
                    Ok(_) => {
                        self.link.order(Order::Refresh);
                        self.say(Ok(format!("{} is in your library.", job.name)));
                    }
                    Err(Error::Cancelled) => self.say(Ok("Cancelled. Nothing was saved.".into())),
                    Err(e) => self.say(Err(format!("{} could not be made. {e}", job.name))),
                }
            }
        }
    }

    fn opened(&mut self, source: Source, clip: Clip) {
        let same = source.path.is_some() && source.path == self.source.path;
        let clip = Arc::new(clip);
        self.source = Source { length: clip.duration, clip: Some(clip.clone()), ..source };
        if !same {
            let stem = Path::new(&self.source.name).file_stem().unwrap_or_default();
            self.name = stem.to_string_lossy().into_owned();
            // Better an empty screen for a moment than the wrong picture.
            self.preview = None;
            self.looks.fill(None);
        }
        self.frame = 0;
        self.engine.show(clip);
        self.restyle();
        self.playing = true;
        self.draw_looks();
    }

    /// Puts a picture or video on the desktop unchanged, keeping a copy in the library.
    pub fn use_as_is(&mut self, file: PathBuf, name: String) {
        if file.starts_with(self.paths.library()) {
            self.link.order(Order::Set(Wallpaper::File(file), self.target.clone()));
            return;
        }
        if let Some(job) = &self.job {
            self.say(Err(format!("Wait until {} is done.", job.name)));
            return;
        }
        let extension = file.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        let output = self.paths.new_file(&name, &extension);
        let library = self.paths.library();
        self.bring(Wallpaper::File(output.clone()).name(), move || {
            std::fs::create_dir_all(&library)?;
            std::fs::copy(&file, &output)?;
            Ok(output)
        });
    }

    /// Takes the wallpaper out of a zip file into the library and puts it on the desktop.
    pub fn add_bundle(&mut self, file: PathBuf) {
        if let Some(job) = &self.job {
            self.say(Err(format!("Wait until {} is done.", job.name)));
            return;
        }
        let name = bundle::title(&file);
        let paths = self.paths.clone();
        self.page = Page::Create;
        self.bring(name.clone(), move || bundle::unpack(&file, &name, &paths));
    }

    fn bring(&mut self, name: String, work: impl FnOnce() -> std::io::Result<PathBuf> + Send + 'static) {
        let (tell, done) = channel();
        self.job = Some(Job {
            name,
            copying: true,
            then_set: true,
            start: 0.0,
            total: None,
            frames: Default::default(),
            millis: Default::default(),
            stop: Default::default(),
            done,
        });
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let _ = tell.send(work().map_err(Into::into));
            ctx.request_repaint();
        });
    }

    fn bake(&mut self, then_set: bool) {
        let Some(clip) = self.source.clip.clone() else { return };
        let options = self.options();
        let output = self.paths.new_wallpaper(&self.name);
        let name = Wallpaper::File(output.clone()).name();
        let (tell, done) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (frames, millis) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let rest = self.source.length.map(|l| (l - self.framing.start).max(0.0));
        self.job = Some(Job {
            name,
            copying: false,
            then_set,
            start: self.framing.start,
            total: self.framing.length.or(rest),
            frames: frames.clone(),
            millis: millis.clone(),
            stop: stop.clone(),
            done,
        });
        let (path, library) = (self.source.path.clone(), self.paths.library());
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            shell::lower_thread_priority();
            let work = || {
                std::fs::create_dir_all(&library)?;
                match &path {
                    Some(path) => bake_while(path, &output, &options, &mut |p: Progress| {
                        frames.store(p.frames, Ordering::Relaxed);
                        millis.store((p.secs * 1000.0) as u64, Ordering::Relaxed);
                        !stop.load(Ordering::Relaxed)
                    }),
                    None => clip.bake(&output, &options),
                }
                .map(|_| output)
            };
            let _ = tell.send(work().map_err(Into::into));
            ctx.request_repaint();
        });
    }
}

fn gap(ui: &mut Ui) {
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(2.0);
}

fn character_controls(ui: &mut Ui, style: &mut Style) {
    let label = ui.label("Characters");
    ComboBox::from_id_salt("characters")
        .selected_text(style.set.label())
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for (set, label) in Set::ALL {
                ui.selectable_value(&mut style.set, set, label);
            }
        })
        .response
        .labelled_by(label.id);
    if style.set == Set::Own {
        let field = TextEdit::singleline(&mut style.own)
            .font(theme::mono())
            .hint_text("Type letters, such as your name")
            .margin(Margin::symmetric(10, 8))
            .desired_width(f32::INFINITY);
        if ui.add(field).changed() {
            // Only what can be drawn; the rest never gets into the field.
            style.own.retain(|c| c.is_ascii_graphic());
        }
    }
    let mut size = style.size as f32;
    if theme::slider(ui, "Character size", &mut size, 8.0..=40.0, |v| format!("{v:.0} px")) {
        style.size = size.round() as u16;
    }
}

fn color_controls(ui: &mut Ui, style: &mut Style) {
    ui.label("Colour of the letters");
    let choices = [(true, "From picture"), (false, "One colour")];
    theme::choice(ui, "Colour of the letters", &mut style.picture_colors, &choices);
    if style.picture_colors {
        theme::slider(ui, "Vividness", &mut style.saturation, 0.0..=2.5, percent);
    } else {
        theme::chips(ui, "Letters", &mut style.ink, &INKS);
    }
    theme::chips(ui, "Background", &mut style.background, &PAPERS);
}

fn tone_controls(ui: &mut Ui, style: &mut Style) {
    let signed = |v: f32| format!("{:+.0}", v * 100.0);
    theme::slider(ui, "Brightness", &mut style.brightness, -1.0..=1.0, signed);
    theme::slider(ui, "Contrast", &mut style.contrast, 0.4..=2.5, percent);
    theme::slider(ui, "Glow", &mut style.glow, 0.0..=1.0, percent);
    if style.follows_edges() {
        theme::slider(ui, "Follow outlines", &mut style.edges, 0.0..=1.0, percent);
    }
    if theme::switch(ui, "Swap light and dark", "", style.invert) {
        style.invert ^= true;
    }
}

fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}
