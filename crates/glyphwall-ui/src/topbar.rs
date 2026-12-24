//! The floating bar across the top: the pages, and what is on the desktop right now.

use crate::app::{App, Page};
use crate::link::{Order, Snapshot};
use crate::motion;
use crate::theme::{self, Icon, Key};
use eframe::egui::*;
use glyphwall_win::shell;

/// Narrower windows than this drop the name beside the logo and the words about the state.
const ROOMY: f32 = 1120.0;
const DONATE: &str = "https://buymeacoffee.com/asimhassanop";

impl App {
    pub fn top_bar(&mut self, ui: &mut Ui, now: &Snapshot) {
        let tight = ui.ctx().content_rect().width() < ROOMY;
        let frame = theme::pane()
            .corner_radius(30)
            .outer_margin(Margin { left: 16, right: 16, top: 12, bottom: 0 })
            .inner_margin(Margin::symmetric(14, 8));
        Panel::top("bar").exact_size(78.0).resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.add(Image::new((self.logo.id(), vec2(30.0, 30.0))));
                if !tight {
                    ui.label(RichText::new("GlyphWall").font(FontId::monospace(18.0)));
                }
                ui.add_space(if tight { 6.0 } else { 26.0 });
                self.tabs(ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.donate(ui);
                    ui.add_space(8.0);
                    self.desktop_controls(ui, now, tight);
                });
            });
        });
    }

    /// Opens the maker's Buy Me a Coffee page in the browser.
    fn donate(&mut self, ui: &mut Ui) {
        if theme::key(ui, "Donate", Key::Plain).on_hover_text("Buy me a coffee").clicked() {
            if let Err(e) = shell::open_url(DONATE) {
                self.say(Err(format!("The page could not be opened. {e}")));
            }
        }
    }

    fn tabs(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = 4.0;
        let slot = ui.painter().add(Shape::Noop);
        let mut chosen = None;
        let mut first = None;
        for (page, _, label) in Page::ALL {
            let selected = self.page == page;
            let width = 34.0 + label.len() as f32 * 8.0;
            let (rect, tab) = ui.allocate_exact_size(vec2(width, 38.0), Sense::click());
            tab.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, label));
            first.get_or_insert(rect.left());
            if selected {
                chosen = Some(rect);
            }
            let hover = motion::toward(ui.ctx(), tab.id, tab.hovered() && !selected, motion::QUICK);
            ui.painter().rect_filled(rect, 19.0, theme::KEY.gamma_multiply(hover));
            let under = motion::toward(ui.ctx(), tab.id.with("under"), selected, motion::SLIDE);
            let ink = theme::MUTED.lerp_to_gamma(theme::ON_FROST, under);
            let spot = rect.center() + theme::SETTLE;
            ui.painter().text(spot, Align2::CENTER_CENTER, label, FontId::proportional(16.0), ink);
            theme::focus_ring(ui, &tab, rect);
            if tab.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.page = page;
                self.recording = None;
            }
        }
        // One drop of light that travels from page to page, stretching to each name.
        if let (Some(rect), Some(first)) = (chosen, first) {
            let along = motion::glide(ui.ctx(), Id::unique("nav"), rect.left() - first, motion::SLIDE);
            let width = motion::glide(ui.ctx(), Id::unique("nav width"), rect.width(), motion::SLIDE);
            let pill = Rect::from_min_size(pos2(first + along, rect.top()), vec2(width, rect.height()));
            ui.painter().set(slot, Shape::rect_filled(pill, 19.0, theme::FROST));
        }
    }

    /// Laid out from the right.
    fn desktop_controls(&mut self, ui: &mut Ui, now: &Snapshot, tight: bool) {
        ui.spacing_mut().item_spacing.x = 6.0;
        if !now.running {
            if theme::tool_key(ui, Icon::Power, "Start", tight).on_hover_text("Put the last wallpaper back").clicked() {
                self.link.order(Order::Start);
            }
            status(ui, theme::LAMP_OFF, "Wallpaper is off", tight);
            return;
        }
        if theme::tool_key(ui, Icon::Power, "Turn off", true).on_hover_text("Back to your normal wallpaper").clicked() {
            self.link.order(Order::Stop);
        }
        if theme::tool_key(ui, Icon::Next, "Next", true).on_hover_text("Next wallpaper").clicked() {
            self.link.order(Order::Next);
        }
        let (icon, pause) = if now.user_paused() { (Icon::Play, "Continue") } else { (Icon::Pause, "Pause") };
        if theme::tool_key(ui, icon, pause, true).clicked() {
            self.link.order(Order::TogglePause);
        }
        let (state, color) = state(now.get("state"));
        let names: Vec<_> = now.shown().iter().map(|w| w.name()).collect();
        let text = match names.as_slice() {
            [one] => format!("{one} {state}"),
            [one, two] => format!("{one} and {two} {}", plural(state)),
            more => format!("{} wallpapers {}", more.len(), plural(state)),
        };
        ui.add_space(8.0);
        status(ui, color, &text, tight);
    }
}

/// The lamp with the state in words beside it; in a narrow window the words wait for the pointer.
fn status(ui: &mut Ui, color: Color32, text: &str, tight: bool) {
    if tight {
        // The words are still there for screen readers and under the pointer.
        let (rect, spot) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 7.0, color.gamma_multiply(0.25));
        ui.painter().circle_filled(rect.center(), 4.5, color);
        spot.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
        spot.on_hover_text(text);
        return;
    }
    let room = ui.available_width().max(60.0);
    ui.allocate_ui_with_layout(vec2(room, 24.0), Layout::right_to_left(Align::Center), |ui| {
        ui.add(Label::new(RichText::new(text).color(theme::MUTED)).truncate().selectable(false));
        theme::lamp(ui, color);
    });
}

/// The same for several wallpapers: "are moving", "rest behind your windows".
fn plural(state: &str) -> String {
    state.replacen("is ", "are ", 1).replacen("rests", "rest", 1)
}

/// The wallpaper's state in words, and the colour of its lamp.
fn state(state: &str) -> (&'static str, Color32) {
    let text = match state {
        "Active" => return ("is moving", theme::LAMP_ON),
        "Idle" => return ("is still", theme::LAMP_ON),
        "Paused-User" => "is paused",
        "Paused-Fullscreen" => "rests while an app fills the screen",
        "Paused-Occluded" => "rests behind your windows",
        "Paused-BatterySaver" => "rests to save the battery",
        "Paused-Remote" => "rests during remote desktop",
        _ => "rests",
    };
    (text, theme::LAMP_WAIT)
}
