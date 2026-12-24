//! Making a wallpaper by hand: a picture or video, ready-made looks, effects, mouse reactions, a
//! clock and a line of text. The preview is the player's own renderer.

use crate::app::App;
use crate::link::Order;
use crate::theme::{self, Key};
use crate::view::View;
use eframe::egui::*;
use glyphwall_core::config::{Plain, Wallpaper};
use glyphwall_core::design::{self, ClockStyle, Design, Font, Spot, EXTENSION};
use glyphwall_player::Live;
use glyphwall_win::tray;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::thread;

const FILTER: &str = "Pictures, videos and scenes\0\
    *.gscene;*.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp;*.mp4;*.m4v;*.mov;*.mkv;*.webm;*.avi;*.wmv\0\
    All files\0*.*\0\0";
const HISTORY: usize = 60;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Looks,
    Image,
    Light,
    Air,
    Mouse,
    Text,
}

const TABS: [(Tab, &str); 6] = [
    (Tab::Looks, "Looks"),
    (Tab::Image, "Image"),
    (Tab::Light, "Light"),
    (Tab::Air, "Air"),
    (Tab::Mouse, "Mouse"),
    (Tab::Text, "Text"),
];

pub struct Editor {
    pub design: Design,
    pub name: String,
    pub picture: Option<PathBuf>,
    /// The scene being changed; `None` until it is first saved.
    pub scene: Option<PathBuf>,
    pub tab: Tab,
    /// The design as of the last finished change, and the ones before and after it.
    settled: Design,
    undo: Vec<Design>,
    redo: Vec<Design>,
    picking: Option<Receiver<Option<PathBuf>>>,
    view: Option<View>,
}

/// Something moves at once, so there is something to adjust.
fn fresh() -> Design {
    Design::default().preset("Showroom")
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            design: fresh(),
            name: String::new(),
            picture: None,
            scene: None,
            tab: Tab::Looks,
            settled: fresh(),
            undo: Vec::new(),
            redo: Vec::new(),
            picking: None,
            view: None,
        }
    }
}

impl Editor {
    /// Notes a finished change, so it can be taken back. A slider being dragged is one change.
    pub fn settle(&mut self) {
        if self.design != self.settled {
            self.undo.push(std::mem::replace(&mut self.settled, self.design.clone()));
            if self.undo.len() > HISTORY {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    pub fn undo(&mut self) {
        self.settle();
        if let Some(before) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.settled, before.clone()));
            self.design = before;
        }
    }

    pub fn redo(&mut self) {
        if let Some(after) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.settled, after.clone()));
            self.design = after;
        }
    }
}

fn percent(v: f32) -> String {
    format!("{:.0} %", v * 100.0)
}

fn signed(v: f32) -> String {
    format!("{:+.0}", v * 100.0)
}

fn color(ui: &mut Ui, name: &str, value: &mut u32) {
    let mut rgb = [(*value >> 16) as u8, (*value >> 8) as u8, *value as u8];
    let chips = [([255, 255, 255], "White"), ([255, 82, 72], "Red"), ([255, 196, 92], "Amber"), ([110, 190, 255], "Blue")];
    if theme::chips(ui, name, &mut rgb, &chips) {
        *value = u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]);
    }
}

fn place(ui: &mut Ui, name: &str, spot: &mut Spot) {
    let label = ui.label(name);
    ComboBox::from_id_salt(name)
        .selected_text(Spot::ALL[*spot as usize].2)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for (value, _, text) in Spot::ALL {
                ui.selectable_value(spot, value, text);
            }
        })
        .response
        .labelled_by(label.id);
}

fn flip(ui: &mut Ui, label: &str, on: &mut bool) {
    if theme::switch(ui, label, "", *on) {
        *on = !*on;
    }
}

impl App {
    /// Takes a picture or video to work on, or a saved scene to change.
    pub fn edit(&mut self, path: &Path) {
        let editor = &mut self.editor;
        let name = Wallpaper::File(path.to_path_buf()).name();
        if Plain::of(path) == Some(Plain::Design) {
            let Ok(design) = Design::load(path) else {
                self.say(Err(format!("{name} could not be read.")));
                return;
            };
            editor.picture = Some(design.image_path(path));
            editor.design = design;
            editor.scene = Some(path.to_path_buf());
        } else if Plain::of(path).is_some() {
            editor.picture = Some(path.to_path_buf());
            editor.scene = None;
        } else {
            self.say(Err(format!("{name} is not a picture or video.")));
            return;
        }
        editor.name = name;
        editor.settled = editor.design.clone();
        editor.undo.clear();
        editor.redo.clear();
        editor.view = None;
        let Some(picture) = editor.picture.clone() else { return };
        let design = editor.design.clone();
        match View::open(|stage| Live::edit(stage, &picture, design, |_| {})) {
            Ok(view) => editor.view = Some(view),
            Err(e) => self.say(Err(format!("It cannot be previewed. {e}"))),
        }
    }

    /// Saves the scene and returns its file.
    pub fn save_scene(&mut self) -> Option<PathBuf> {
        let editor = &mut self.editor;
        let picture = editor.picture.clone()?;
        // A new name makes a new wallpaper; the same one changes it.
        let existing = editor.scene.clone().filter(|s| Wallpaper::File(s.clone()).name() == editor.name.trim());
        match design::save(&self.paths, &editor.name, &editor.design, &picture, existing.as_deref()) {
            Ok(scene) => {
                // Carry on with the library's copy of the picture.
                if let Ok(saved) = Design::load(&scene) {
                    editor.picture = Some(saved.image_path(&scene));
                    editor.design = saved.clone();
                    editor.settled = saved;
                }
                editor.name = Wallpaper::File(scene.clone()).name();
                editor.scene = Some(scene.clone());
                self.cards.remove(&Wallpaper::File(scene.clone()));
                self.gallery = Default::default();
                self.say(Ok(format!("{} is saved in the library.", self.editor.name)));
                Some(scene)
            }
            Err(e) => {
                self.say(Err(format!("It could not be saved. {e}")));
                None
            }
        }
    }

    fn editor_preview(&mut self, ui: &mut Ui) {
        let width = ui.available_width().min((ui.available_height() - 56.0) * 16.0 / 9.0).max(160.0);
        let (rect, response) = ui.allocate_exact_size(vec2(width, width * 9.0 / 16.0), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, "Preview"));
        ui.painter().rect_filled(rect, 20.0, Color32::from_black_alpha(160));
        let Some(view) = &mut self.editor.view else {
            let font = FontId::proportional(17.0);
            let words = "Open a picture or video to start";
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, words, font, theme::MUTED);
            return;
        };
        view.live.set_design(self.editor.design.clone());
        if let Err(e) = view.show(ui, rect, &response, 20.0) {
            self.editor.view = None;
            self.say(Err(format!("The preview stopped. {e}")));
        }
    }

    fn editor_controls(&mut self, ui: &mut Ui) {
        let editor = &mut self.editor;
        let d = &mut editor.design;
        match editor.tab {
            Tab::Looks => {
                ui.label(RichText::new("A look is a starting point; change anything after.").color(theme::MUTED));
                for name in Design::PRESETS {
                    let look = d.preset(name);
                    let kind = if look == *d { Key::Signal } else { Key::Plain };
                    if theme::sized_key(ui, name, kind, ui.available_width()).clicked() {
                        *d = look;
                    }
                }
            }
            Tab::Image => {
                theme::slider(ui, "Brightness", &mut d.brightness, 0.3..=1.7, percent);
                theme::slider(ui, "Contrast", &mut d.contrast, 0.5..=1.5, percent);
                theme::slider(ui, "Saturation", &mut d.saturation, 0.0..=2.0, percent);
                theme::slider(ui, "Warmth", &mut d.warmth, -1.0..=1.0, signed);
                theme::slider(ui, "Hue", &mut d.hue, -180.0..=180.0, |v| format!("{v:.0}°"));
                theme::slider(ui, "Vignette", &mut d.vignette, 0.0..=1.0, percent);
                theme::slider(ui, "Zoom", &mut d.zoom, 1.0..=2.0, percent);
                theme::slider(ui, "Move sideways", &mut d.pan_x, -1.0..=1.0, signed);
                theme::slider(ui, "Move up or down", &mut d.pan_y, -1.0..=1.0, signed);
                theme::slider(ui, "Film grain", &mut d.grain, 0.0..=1.0, percent);
                theme::slider(ui, "Colour fringe", &mut d.aberration, 0.0..=1.0, percent);
            }
            Tab::Light => {
                theme::slider(ui, "Slow drift", &mut d.drift, 0.0..=1.0, percent);
                theme::slider(ui, "Flowing light", &mut d.flow, 0.0..=1.0, percent);
                theme::slider(ui, "Glow", &mut d.glow, 0.0..=1.0, percent);
                theme::slider(ui, "Sun rays", &mut d.rays, 0.0..=1.0, percent);
                theme::slider(ui, "Reflection sweep", &mut d.sweep, 0.0..=1.0, percent);
            }
            Tab::Air => {
                theme::slider(ui, "Dust", &mut d.dust, 0.0..=1.0, percent);
                theme::slider(ui, "Snow", &mut d.snow, 0.0..=1.0, percent);
                theme::slider(ui, "Rain", &mut d.rain, 0.0..=1.0, percent);
                theme::slider(ui, "Fireflies", &mut d.fireflies, 0.0..=1.0, percent);
                color(ui, "Particle colour", &mut d.particle_color);
            }
            Tab::Mouse => {
                theme::slider(ui, "Depth", &mut d.parallax, 0.0..=1.0, percent);
                theme::slider(ui, "Spotlight", &mut d.spotlight, 0.0..=1.0, percent);
                theme::slider(ui, "Click ripples", &mut d.ripples, 0.0..=1.0, percent);
                theme::slider(ui, "Smoothness", &mut d.smoothing, 0.0..=1.0, percent);
            }
            Tab::Text => {
                place(ui, "Clock", &mut d.clock);
                if d.clock != Spot::Off {
                    let label = ui.label("Clock style");
                    ComboBox::from_id_salt("clock style")
                        .selected_text(ClockStyle::ALL[d.clock_style as usize].2)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for (style, _, name) in ClockStyle::ALL {
                                ui.selectable_value(&mut d.clock_style, style, name);
                            }
                        })
                        .response
                        .labelled_by(label.id);
                    theme::slider(ui, "Clock size", &mut d.clock_size, 0.5..=2.5, percent);
                    color(ui, "Clock colour", &mut d.clock_color);
                    flip(ui, "Show the date", &mut d.date);
                    flip(ui, "Show seconds", &mut d.seconds);
                    flip(ui, "Twelve-hour clock", &mut d.half_day);
                }
                let label = ui.label("Your own words");
                let field = TextEdit::singleline(&mut d.text)
                    .hint_text("A name or a motto")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 8))
                    .char_limit(80);
                ui.add(field).labelled_by(label.id);
                if !d.text.trim().is_empty() {
                    place(ui, "Words", &mut d.text_at);
                    theme::slider(ui, "Words size", &mut d.text_size, 0.5..=3.0, percent);
                    color(ui, "Words colour", &mut d.text_color);
                }
                let label = ui.label("Lettering");
                ComboBox::from_id_salt("font")
                    .selected_text(Font::ALL[d.font as usize].2)
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for (font, _, name, ..) in Font::ALL {
                            ui.selectable_value(&mut d.font, font, name);
                        }
                    })
                    .response
                    .labelled_by(label.id);
            }
        }
        ui.add_space(12.0);
    }

    /// The scenes already saved, to carry on with one.
    fn saved_scenes(&mut self, ui: &mut Ui) {
        let mut chosen = None;
        // As tall as the buttons beside it.
        ui.spacing_mut().interact_size.y = 40.0;
        ui.menu_button("My scenes", |ui| {
            let scenes: Vec<PathBuf> = self
                .paths
                .wallpapers()
                .into_iter()
                .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION)))
                .collect();
            if scenes.is_empty() {
                ui.label("None saved yet.");
            }
            for scene in scenes {
                if ui.button(Wallpaper::File(scene.clone()).name()).clicked() {
                    chosen = Some(scene);
                }
            }
        });
        if let Some(scene) = chosen {
            self.edit(&scene);
        }
    }

    pub fn editor_page(&mut self, ui: &mut Ui) {
        if let Some(picked) = &self.editor.picking {
            match picked.try_recv() {
                Err(TryRecvError::Empty) => {}
                got => {
                    self.editor.picking = None;
                    if let Ok(Some(path)) = got {
                        self.edit(&path);
                    }
                }
            }
        }
        Frame::new().inner_margin(Margin { left: 24, right: 18, top: 18, bottom: 12 }).show(ui, |ui| {
            let mut open = false;
            theme::title(ui, "Editor", "Move and click over the preview to try the mouse effects.", |ui| {
                open = theme::key(ui, "Open a file", Key::Plain).clicked();
                self.saved_scenes(ui);
                if theme::key(ui, "Redo", Key::Plain).clicked() {
                    self.editor.redo();
                }
                if theme::key(ui, "Undo", Key::Plain).clicked() {
                    self.editor.undo();
                }
            });
            if open && self.editor.picking.is_none() {
                let (tell, picked) = channel();
                self.editor.picking = Some(picked);
                let ctx = self.ctx.clone();
                thread::spawn(move || {
                    let _ = tell.send(tray::pick_file("Open a picture, video or scene", FILTER, None));
                    ctx.request_repaint();
                });
            }
            ui.add_space(12.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                let side = 360.0;
                let left = vec2((ui.available_width() - side - 18.0).max(160.0), ui.available_height());
                ui.allocate_ui_with_layout(left, Layout::top_down(Align::Min), |ui| {
                    ui.set_width(left.x);
                    self.editor_preview(ui);
                    ui.add_space(10.0);
                    let ready = self.editor.picture.is_some();
                    let (mut save, mut set) = (false, false);
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(ready, |ui| {
                            set = theme::key(ui, "Save and set", Key::Signal).clicked();
                            save = theme::key(ui, "Save", Key::Plain).clicked();
                        });
                        let label = ui.label("Name");
                        let field = TextEdit::singleline(&mut self.editor.name)
                            .desired_width(ui.available_width())
                            .margin(Margin::symmetric(10, 8))
                            .char_limit(100);
                        ui.add(field).labelled_by(label.id);
                    });
                    if save || set {
                        if let Some(scene) = self.save_scene() {
                            if set {
                                self.link.order(Order::Set(Wallpaper::File(scene), self.target.clone()));
                            }
                        }
                    }
                });
                ui.vertical(|ui| {
                    theme::choice(ui, "Section", &mut self.editor.tab, &TABS);
                    ui.add_space(8.0);
                    ScrollArea::vertical().id_salt(self.editor.tab as u8).auto_shrink(false).show(ui, |ui| {
                        ui.set_max_width(ui.available_width() - 14.0);
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        self.editor_controls(ui);
                    });
                });
            });
        });
        if !ui.input(|i| i.pointer.any_down()) && !ui.ctx().memory(|m| m.focused().is_some()) {
            self.editor.settle();
        }
    }
}
