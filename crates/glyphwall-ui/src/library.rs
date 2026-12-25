//! Every wallpaper there is: a large live stage for the one being looked at, and a contact sheet of
//! all of them beside it. A click on the sheet puts one on the desktop.

use crate::app::{App, Card, Page};
use crate::link::{Order, Snapshot};
use crate::motion;
use crate::online::GetMore;
use crate::search::Search;
use crate::theme::{self, Icon, Key};
use crate::view::View;
use eframe::egui::*;
use glyphwall_core::config::{Plain, Wallpaper};
use glyphwall_core::design::Design;
use glyphwall_player::Live;
use glyphwall_core::config::Tune;
use glyphwall_player::Span;
use glyphwall_core::BUILTINS;
use glyphwall_win::{shell, tray};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The contact sheet's cards: two abreast, or one in a narrow window.
const NARROWEST: f32 = 180.0;
const WIDEST: f32 = 300.0;
const GAP: f32 = 12.0;
/// How long the pointer rests on a card before the stage turns to it.
const DWELL: f32 = 0.25;
/// The strip at the foot of a picture that carries its name.
const FOOT: f32 = 64.0;

/// What the stage is showing.
#[derive(Default)]
pub struct Gallery {
    /// The card last rested on; without one, what is on the desktop.
    looking: Option<Wallpaper>,
    hovered: Option<(Wallpaper, Instant)>,
    view: Option<(Wallpaper, Option<View>)>,
    /// How the view plays its file.
    tune: Tune,
}

/// The picture or video behind a wallpaper that is shown as it is.
fn source_of(path: &Path) -> Option<PathBuf> {
    match Plain::of(path)? {
        Plain::Design => Design::load(path).ok().map(|d| d.image_path(path)),
        _ => Some(path.to_path_buf()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Own,
    BuiltIn,
}

impl App {
    pub fn library_page(&mut self, ui: &mut Ui, now: &Snapshot) {
        Frame::new().inner_margin(Margin { left: 24, right: 12, top: 18, bottom: 0 }).show(ui, |ui| {
            let count = format!("{} wallpapers. Click one to put it on your desktop.", BUILTINS.len() + now.files.len());
            theme::title(ui, "Library", &count, |ui| {
                if theme::icon_key(ui, Icon::Plus, "Make a new one").clicked() {
                    self.page = Page::Create;
                }
                if theme::icon_key(ui, Icon::Tiles, "Wallpaper Engine").clicked() {
                    self.show_workshop();
                }
                if theme::key(ui, "Get more", Key::Plain).clicked() {
                    self.get_more = Some(GetMore::open());
                }
                if theme::key(ui, "Search", Key::Plain).clicked() {
                    self.search = Some(Search::open());
                }
                if theme::icon_key(ui, Icon::Folder, "Show folder").clicked() {
                    let folder = self.paths.library();
                    let _ = std::fs::create_dir_all(&folder);
                    tray::open_folder(&folder);
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.allocate_ui(vec2(330.0, 40.0), |ui| {
                    let options = [(Filter::All, "All"), (Filter::Own, "Yours"), (Filter::BuiltIn, "Built in")];
                    theme::choice(ui, "Show", &mut self.filter, &options);
                });
                if now.screens.len() > 1 {
                    ui.add_space(16.0);
                    self.screen_chooser(ui);
                }
            });
            ui.add_space(12.0);
            let room = ui.available_size();
            // The sheet keeps to the right; the stage takes the rest.
            let sheet = (room.x * 0.36).clamp(NARROWEST + 16.0, 2.0 * WIDEST + GAP + 16.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                let left = vec2(room.x - sheet - 18.0, room.y);
                ui.allocate_ui_with_layout(left, Layout::top_down(Align::Min), |ui| {
                    ui.set_width(left.x);
                    self.showcase(ui, now);
                });
                ui.vertical(|ui| {
                    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                        ui.set_max_width(sheet - 10.0);
                        // What people made themselves comes first, once there is something.
                        let own_first = !now.files.is_empty();
                        for own in [own_first, !own_first] {
                            let wanted = if own { Filter::Own } else { Filter::BuiltIn };
                            if self.filter == Filter::All || self.filter == wanted {
                                match own {
                                    true => self.own(ui, now),
                                    false => self.built_in(ui, now),
                                }
                                ui.add_space(20.0);
                            }
                        }
                    });
                });
            });
        });
        self.confirm_removal(ui.ctx());
        self.workshop_dialog(ui.ctx());
        self.get_more_dialog(ui.ctx());
        self.search_dialog(ui.ctx());
    }

    /// The wallpaper being looked at, large and alive, with what can be done with it.
    fn showcase(&mut self, ui: &mut Ui, now: &Snapshot) {
        let on_desktop = now.shown().first().map(|w| (**w).clone());
        let gone = |w: &Wallpaper| matches!(w, Wallpaper::File(p) if !p.exists());
        let looking = self.gallery.looking.clone().filter(|w| !gone(w)).or(on_desktop);
        let Some(wallpaper) = looking else { return };

        let room = ui.available_size();
        let width = room.x.min((room.y - 118.0).max(90.0) * 16.0 / 9.0);
        let (rect, response) = ui.allocate_exact_size(vec2(width, width * 9.0 / 16.0), Sense::click_and_drag());
        let name = wallpaper.name();
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, format!("Stage: {name}")));
        let shade = Shadow { offset: [0, 14], blur: 40, spread: 0, color: Color32::from_black_alpha(150) };
        ui.painter().add(shade.as_shape(rect, 20.0));
        ui.painter().rect_filled(rect, 20.0, theme::SCREEN);
        // Pictures, videos and scenes run here as they would on the desktop.
        // A change of how it is played needs a new view as well.
        let tune = wallpaper.plain().map_or_else(Tune::default, |p| now.config.tune(p));
        if self.gallery.tune != tune {
            (self.gallery.tune, self.gallery.view) = (tune, None);
        }
        if self.gallery.view.as_ref().is_none_or(|v| v.0 != wallpaper) {
            let view = wallpaper.plain().and_then(|path| {
                let (mouse, color, tune) = (now.config.mouse, now.config.mouse_color, now.config.tune(path));
                View::open(|stage| {
                    let span = Span::alone(stage.size());
                    Live::open(stage, path, mouse, color, Tune { volume: 0, ..tune }, span, |_| {})
                })
                .ok()
            });
            self.gallery.view = Some((wallpaper.clone(), view));
        }
        let mut live = false;
        if let Some((_, Some(view))) = &mut self.gallery.view {
            live = view.show(ui, rect, &response, 20.0).is_ok();
        }
        if !live {
            match self.cards.get(&wallpaper) {
                Some(Card::Ready(texture)) => theme::cover(ui, rect, texture, 20.0),
                None => {
                    self.engine.card(wallpaper.clone(), now.config.letters, now.config.tint);
                    self.cards.insert(wallpaper.clone(), Card::Asked);
                }
                state => {
                    let words = if matches!(state, Some(Card::Broken(_))) { "cannot be shown" } else { "drawing" };
                    let font = FontId::monospace(15.0);
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, words, font, theme::MUTED);
                }
            }
        }
        ui.painter().rect_stroke(rect, 20.0, Stroke::new(1.0, theme::GLINT), StrokeKind::Inside);

        ui.add_space(12.0);
        ui.add(Label::new(RichText::new(&name).font(FontId::proportional(34.0))).truncate().selectable(false));
        let plain = wallpaper.plain();
        let kind = match plain.and_then(Plain::of) {
            Some(Plain::Picture) => "Picture, reacts to the mouse",
            Some(Plain::Video) => "Video, reacts to the mouse",
            Some(Plain::Design) => "Made in the Editor",
            None => "Drawn in letters",
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let trying = now.get("trying");
            // Once it is there, the button gives way to a plain statement of it.
            if !trying.is_empty() {
                ui.label(format!("Trying a wallpaper, {trying} s left"));
                if theme::key(ui, "Keep it", Key::Signal).clicked() {
                    self.link.order(Order::EndTrial(true));
                }
                if theme::key(ui, "Go back", Key::Plain).clicked() {
                    self.link.order(Order::EndTrial(false));
                }
                ui.add_space(8.0);
            } else if now.shows(&wallpaper, self.target.as_deref()) {
                theme::lamp(ui, theme::LAMP_ON);
                ui.label("On your desktop");
                ui.add_space(8.0);
            } else {
                if theme::key(ui, "Set on desktop", Key::Signal).clicked() {
                    self.link.order(Order::Set(wallpaper.clone(), self.target.clone()));
                }
                if theme::key(ui, "Try", Key::Plain).clicked() {
                    self.link.order(Order::Try(wallpaper.clone(), self.target.clone()));
                }
            }
            if let Some(path) = plain {
                if Plain::of(path) != Some(Plain::Design) {
                    self.playback(ui, path, now.config.tune(path));
                }
                if theme::key(ui, "Edit", Key::Plain).clicked() {
                    self.edit(path);
                    self.page = Page::Editor;
                }
                if theme::key(ui, "Convert to ASCII", Key::Plain).clicked() {
                    self.letters_from(path);
                }
            }
            ui.add_space(8.0);
            ui.add(Label::new(RichText::new(kind).color(theme::MUTED)).truncate().selectable(false));
        });
    }

    /// Speed, mirroring and volume of one picture or video.
    fn playback(&mut self, ui: &mut Ui, file: &Path, tune: Tune) {
        let mut next = tune;
        ui.menu_button("Playback", |ui| {
            ui.checkbox(&mut next.flip, "Mirrored");
            if Plain::of(file) == Some(Plain::Video) || file.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif")) {
                ui.separator();
                ui.label("Speed");
                for percent in [50, 75, 100, 150, 200] {
                    ui.radio_value(&mut next.speed, percent, format!("{percent}%"));
                }
            }
            if Plain::of(file) == Some(Plain::Video) {
                ui.separator();
                ui.label("Sound, on the desktop only");
                for (percent, label) in [(0, "Off"), (25, "25%"), (50, "50%"), (100, "100%")] {
                    ui.radio_value(&mut next.volume, percent, label);
                }
            }
        });
        if next != tune {
            let file = file.to_path_buf();
            self.link.change(move |c| c.set_tune(&file, next));
        }
    }

    /// Draws a picture or video in letters and puts that on the desktop. The Create page shows how
    /// far it is, and its choice of letters and colours is the one used.
    pub fn letters_from(&mut self, path: &Path) {
        match source_of(path) {
            Some(source) => {
                if let Some(job) = &self.job {
                    self.say(Err(format!("Wait until {} is done.", job.name)));
                    return;
                }
                self.page = Page::Create;
                self.convert = Some(source.clone());
                self.open(source);
            }
            None => self.say(Err("There is no picture or video in it.".into())),
        }
    }

    fn built_in(&mut self, ui: &mut Ui, now: &Snapshot) {
        heading(ui, "Built in", BUILTINS.len());
        let built_in = BUILTINS.iter().map(|(id, _)| Wallpaper::Builtin(id)).collect();
        self.cards(ui, now, built_in);
    }

    fn own(&mut self, ui: &mut Ui, now: &Snapshot) {
        heading(ui, "Your own", now.files.len());
        if now.files.is_empty() {
            theme::panel().show(ui, |ui| {
                ui.set_width(ui.available_width() - 40.0);
                ui.label("Nothing here yet.");
                crate::settings::note(
                    ui,
                    "Drop a picture, a GIF or a video anywhere on this window to turn it into letters.",
                );
            });
        } else {
            self.cards(ui, now, now.files.iter().cloned().map(Wallpaper::File).collect());
        }
    }

    fn cards(&mut self, ui: &mut Ui, now: &Snapshot, wallpapers: Vec<Wallpaper>) {
        let room = ui.available_width();
        let columns = ((room + GAP) / (NARROWEST + GAP)).floor().max(1.0);
        let width = ((room - GAP * (columns - 1.0)) / columns).floor().min(WIDEST);
        // The picture keeps the shape of a screen.
        let size = vec2(width, (width * 9.0 / 16.0).round() + 12.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            for (i, wallpaper) in wallpapers.into_iter().enumerate() {
                self.card(ui, now, wallpaper, size, i);
            }
        });
    }

    fn card(&mut self, ui: &mut Ui, now: &Snapshot, wallpaper: Wallpaper, size: Vec2, place: usize) {
        let (rect, card) = ui.allocate_exact_size(size, Sense::click());
        let shown = now.shows(&wallpaper, self.target.as_deref());
        let in_use = now.uses(&wallpaper);
        let name = wallpaper.name();
        card.widget_info(|| {
            WidgetInfo::selected(Role::Button, true, shown, format!("Put {name} on the desktop"))
        });
        // The rest, drawing its picture above all, waits until the card is in view.
        if !ui.is_rect_visible(rect) {
            return;
        }
        // Cards arrive one after the other, lift under the pointer and give way to a press. All of
        // that is only painted: the layout and what can be clicked stay where they are.
        let here = motion::arrival(ui.ctx(), self.arrived.1, (place as f32 * 0.025).min(0.25));
        let hovered = card.hovered() || card.has_focus();
        if hovered {
            match &self.gallery.hovered {
                Some((w, since)) if *w == wallpaper => {
                    if since.elapsed().as_secs_f32() >= DWELL {
                        self.gallery.looking = Some(wallpaper.clone());
                    } else {
                        ui.ctx().request_repaint_after_secs(DWELL);
                    }
                }
                _ => {
                    self.gallery.hovered = Some((wallpaper.clone(), Instant::now()));
                    ui.ctx().request_repaint_after_secs(DWELL);
                }
            }
        }
        let lift = motion::toward(ui.ctx(), card.id, hovered, motion::QUICK);
        let press = motion::toward(ui.ctx(), card.id.with("down"), card.is_pointer_button_down_on(), 0.1);
        let opacity = ui.opacity();
        ui.multiply_opacity(here);
        let rect = rect.translate(vec2(0.0, 12.0 * (1.0 - here) - 3.0 * lift)).shrink(2.0 * press);
        let shade = Shadow { offset: [0, 8], blur: 22, spread: 0, color: Color32::from_black_alpha((130.0 * lift) as u8) };
        ui.painter().add(shade.as_shape(rect, 14.0));
        ui.painter().rect_filled(rect, 14.0, theme::SCREEN);
        let center = rect.center();
        let write = |text: &str, color| {
            ui.painter().text(center, Align2::CENTER_CENTER, text, theme::mono(), color);
        };
        match self.cards.get(&wallpaper) {
            Some(Card::Ready(texture)) => theme::cover(ui, rect, texture, 14.0),
            Some(Card::Asked) => write("drawing", Color32::from_gray(150)),
            Some(Card::Broken(problem)) => {
                write("cannot be shown", theme::LAMP_WAIT);
                card.clone().on_hover_text(problem);
            }
            None => {
                self.engine.card(wallpaper.clone(), now.config.letters, now.config.tint);
                self.cards.insert(wallpaper.clone(), Card::Asked);
            }
        }
        scrim(ui.painter(), rect);
        // What a click will do, said on the picture itself.
        let offer = if shown { 0.0 } else { lift };
        if offer > 0.0 {
            let pill = Rect::from_center_size(center + vec2(0.0, 8.0 * (1.0 - offer) - 6.0), vec2(150.0, 34.0));
            ui.painter().rect_filled(pill, 17.0, theme::FROST.gamma_multiply(offer));
            let ink = theme::ON_FROST.gamma_multiply(offer);
            ui.painter().text(pill.center(), Align2::CENTER_CENTER, "Put on desktop", FontId::proportional(14.0), ink);
        }
        if in_use {
            let badge = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(106.0, 26.0));
            ui.painter().rect_filled(badge, 13.0, Color32::from_black_alpha(200));
            ui.painter().circle_filled(badge.left_center() + vec2(14.0, 0.0), 4.5, theme::LAMP_ON);
            let spot = badge.left_center() + vec2(26.0, 0.0) + theme::SETTLE;
            ui.painter().text(spot, Align2::LEFT_CENTER, "On desktop", theme::small(), theme::INK);
        }
        let edge = match shown {
            true => Stroke::new(3.0, theme::FROST),
            false => Stroke::new(1.0 + lift, theme::LINE.lerp_to_gamma(theme::MUTED, lift)),
        };
        ui.painter().rect_stroke(rect, 14.0, edge, StrokeKind::Inside);

        let bottom = Rect::from_min_max(pos2(rect.left() + 14.0, rect.bottom() - 42.0), rect.max - vec2(8.0, 6.0));
        let mut row = ui.new_child(
            UiBuilder::new().max_rect(bottom).layout(Layout::right_to_left(Align::Center)),
        );
        if let Wallpaper::File(path) = &wallpaper {
            row.menu_button("More", |ui| {
                if ui.button("Show in Explorer").clicked() {
                    if let Err(e) = shell::reveal(path) {
                        self.say(Err(e.to_string()));
                    }
                }
                if Plain::of(path).is_some() {
                    if ui.button("Edit").clicked() {
                        self.edit(path);
                        self.page = Page::Editor;
                    }
                    if ui.button("Convert to ASCII").clicked() {
                        self.letters_from(path);
                    }
                }
                let remove = ui.add_enabled(!in_use, Button::new("Remove"));
                if remove.on_disabled_hover_text("It is on your desktop. Choose another one first.").clicked() {
                    self.removing = Some(path.clone());
                }
            })
            .response
            .widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("More for {name}")));
        }
        row.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add(Label::new(RichText::new(&name).size(16.0).color(theme::INK)).truncate().selectable(false));
        });
        theme::focus_ring(ui, &card, rect);
        ui.set_opacity(opacity);
        if card.on_hover_cursor(CursorIcon::PointingHand).clicked() && !shown {
            self.gallery.looking = Some(wallpaper.clone());
            self.link.order(Order::Set(wallpaper, self.target.clone()));
        }
    }

    fn confirm_removal(&mut self, ctx: &Context) {
        let Some(path) = self.removing.clone() else { return };
        let modal = Modal::new(Id::unique("remove")).frame(theme::dialog()).show(ctx, |ui| {
            ui.set_width(360.0);
            let name = Wallpaper::File(path.clone()).name();
            ui.label(RichText::new(format!("Remove {name}?")).size(18.0));
            ui.label("It goes to the Recycle Bin, so you can bring it back.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let remove = theme::key(ui, "Remove", Key::Plain).clicked();
                if remove {
                    self.cards.remove(&Wallpaper::File(path.clone()));
                    self.link.order(Order::Remove(path.clone()));
                }
                remove | theme::key(ui, "Keep it", Key::Plain).clicked()
            })
            .inner
        });
        if modal.inner || modal.should_close() {
            self.removing = None;
        }
    }
}

/// A section's name, with how many it holds set quietly beside it.
fn heading(ui: &mut Ui, name: &str, count: usize) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).heading());
        ui.label(RichText::new(count.to_string()).font(theme::mono()).color(theme::MUTED));
    });
    ui.add_space(4.0);
}

/// Darkens the foot of a picture, so the name on it can always be read.
fn scrim(painter: &Painter, rect: Rect) {
    const DEEP: u8 = 225;
    // The mesh has square corners; the last stretch is a shape with the card's round ones.
    let (top, end) = (rect.bottom() - FOOT, rect.bottom() - 16.0);
    let dark = Color32::from_black_alpha(DEEP);
    let mut mesh = Mesh::default();
    for (y, color) in [(top, Color32::TRANSPARENT), (end, dark)] {
        mesh.colored_vertex(pos2(rect.left(), y), color);
        mesh.colored_vertex(pos2(rect.right(), y), color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    painter.add(mesh);
    let foot = Rect::from_min_max(pos2(rect.left(), end), rect.max);
    painter.rect_filled(foot, CornerRadius { nw: 0, ne: 0, sw: 14, se: 14 }, dark);
}
