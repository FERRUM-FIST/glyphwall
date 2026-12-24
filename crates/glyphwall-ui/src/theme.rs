//! Colours, type and the handful of controls the window is made of.
//!
//! The window is dark glass standing in front of the wallpaper being made: its light, blurred
//! beyond recognition, shines through every panel. The interface itself has no colour of its own.
//! Frosted white marks what is selected, and one red key does what the window is for.

use crate::motion::{self, QUICK, SLIDE};
use eframe::egui::{self, *};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// White or black at some opacity, already multiplied.
const fn white(alpha: u8) -> Color32 {
    Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha)
}

/// Behind everything, where no light falls.
pub const GROUND: Color32 = Color32::from_rgb(0x0a, 0x0c, 0x10);
/// A pane of smoked glass, about two thirds opaque.
pub const PANEL: Color32 = Color32::from_rgba_premultiplied(11, 13, 17, 168);
/// Popups and dialogs, which cover other text.
pub const SOLID: Color32 = Color32::from_rgb(0x1a, 0x1e, 0x25);
pub const KEY: Color32 = white(22);
pub const KEY_LIT: Color32 = white(40);
pub const LINE: Color32 = white(34);
/// Light caught by the upper edge of a pane.
pub const GLINT: Color32 = white(58);
pub const INK: Color32 = Color32::from_rgb(0xf0, 0xf3, 0xf7);
pub const MUTED: Color32 = Color32::from_rgb(0xaf, 0xb8, 0xc4);
/// Marks what is selected.
pub const FROST: Color32 = Color32::from_rgb(0xe4, 0xea, 0xf2);
pub const ON_FROST: Color32 = Color32::from_rgb(0x12, 0x16, 0x1c);
pub const SIGNAL: Color32 = Color32::from_rgb(0xd2, 0x3a, 0x1f);
pub const SIGNAL_DEEP: Color32 = Color32::from_rgb(0x7c, 0x1f, 0x12);
pub const SCREEN: Color32 = Color32::from_rgb(0x05, 0x06, 0x08);
pub const LAMP_ON: Color32 = Color32::from_rgb(0x6d, 0xe0, 0x8a);
pub const LAMP_WAIT: Color32 = Color32::from_rgb(0xff, 0xbf, 0x47);
pub const LAMP_OFF: Color32 = Color32::from_rgb(0x8a, 0x94, 0xa1);
/// Bahnschrift sits a little high in its line; this puts labels in the optical middle.
pub const SETTLE: Vec2 = vec2(0.0, 1.5);

pub fn body() -> FontId {
    FontId::proportional(15.0)
}

pub fn small() -> FontId {
    FontId::proportional(13.0)
}

pub fn mono() -> FontId {
    FontId::monospace(13.0)
}

/// Uses the lettering that comes with Windows; the built-in fonts of the toolkit fill any gap.
pub fn install(ctx: &Context, animations: bool) {
    let mut fonts = FontDefinitions::default();
    let dir = std::env::var_os("WINDIR").map_or_else(|| r"C:\Windows".into(), std::path::PathBuf::from);
    let mut add = |file: &str, family: FontFamily| {
        if let Ok(bytes) = std::fs::read(dir.join("Fonts").join(file)) {
            fonts.font_data.insert(file.into(), Arc::new(FontData::from_owned(bytes)));
            fonts.families.entry(family).or_default().insert(0, file.into());
        }
    };
    add("segoeui.ttf", FontFamily::Proportional);
    add("bahnschrift.ttf", FontFamily::Proportional);
    add("consola.ttf", FontFamily::Monospace);
    add("CascadiaMono.ttf", FontFamily::Monospace);
    ctx.set_fonts(fonts);
    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, small()),
            (TextStyle::Body, body()),
            (TextStyle::Button, body()),
            (TextStyle::Monospace, mono()),
            (TextStyle::Heading, FontId::proportional(22.0)),
        ]
        .into();
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 8.0);
        s.spacing.interact_size = vec2(40.0, 34.0);
        s.spacing.slider_rail_height = 4.0;
        s.spacing.combo_height = 360.0;
        // Fading to a flat colour would show on glass.
        s.spacing.scroll.fade.strength = 0.0;
        if !animations {
            s.animation_time = 0.0;
        }
        let v = &mut s.visuals;
        *v = Visuals::dark();
        v.panel_fill = GROUND;
        v.window_fill = SOLID;
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(10);
        v.window_stroke = Stroke::new(1.0, LINE);
        v.extreme_bg_color = Color32::from_black_alpha(90);
        v.override_text_color = None;
        v.selection.bg_fill = Color32::from_rgb(0x46, 0x5a, 0x78);
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.popup_shadow = Shadow { offset: [0, 4], blur: 24, spread: 0, color: Color32::from_black_alpha(140) };
        v.window_shadow = v.popup_shadow;
        for (w, fill, line) in [
            (&mut v.widgets.noninteractive, Color32::TRANSPARENT, LINE),
            (&mut v.widgets.inactive, KEY, LINE),
            (&mut v.widgets.hovered, KEY_LIT, GLINT),
            (&mut v.widgets.active, KEY_LIT, FROST),
            (&mut v.widgets.open, KEY_LIT, GLINT),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, line);
            w.fg_stroke = Stroke::new(1.5, INK);
            w.corner_radius = CornerRadius::same(8);
            w.expansion = 0.0;
        }
        // Used by the handles of sliders and scroll bars.
        v.widgets.inactive.bg_fill = Color32::from_rgb(0x59, 0x63, 0x71);
        v.widgets.hovered.bg_fill = Color32::from_rgb(0x7d, 0x89, 0x99);
        v.widgets.active.bg_fill = FROST;
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Plain,
    /// The red one. At most one per page.
    Signal,
}

/// A push button.
pub fn key(ui: &mut Ui, label: &str, kind: Key) -> Response {
    sized_key(ui, label, kind, 0.0)
}

pub fn sized_key(ui: &mut Ui, label: &str, kind: Key, min_width: f32) -> Response {
    push(ui, None, label, kind, min_width, false)
}

/// A push button with a small drawing before its name.
pub fn icon_key(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    push(ui, Some(icon), label, Key::Plain, 0.0, false)
}

/// The same, as the drawing alone where room is short.
pub fn tool_key(ui: &mut Ui, icon: Icon, label: &str, compact: bool) -> Response {
    let response = push(ui, Some(icon), label, Key::Plain, 0.0, compact);
    if compact {
        response.clone().on_hover_text(label);
    }
    response
}

/// Drawn with a few lines each, so they are sharp at every scaling.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Letter,
    Tiles,
    Sliders,
    Play,
    Pause,
    Next,
    Power,
    Folder,
    Plus,
}

impl Icon {
    /// Fills a square `at`; the drawings are laid out on 16 x 16 units.
    pub fn paint(self, painter: &Painter, at: Rect, color: Color32) {
        let unit = at.width() / 16.0;
        let p = |x: f32, y: f32| at.min + vec2(x, y) * unit;
        let pen = Stroke::new(1.6 * unit, color);
        let line = |points: &[(f32, f32)]| {
            painter.add(Shape::line(points.iter().map(|(x, y)| p(*x, *y)).collect(), pen));
        };
        let solid = |points: &[(f32, f32)]| {
            let points = points.iter().map(|(x, y)| p(*x, *y)).collect();
            painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
        };
        let bar = |x: f32, y: f32, w: f32, h: f32| {
            painter.rect_filled(Rect::from_min_size(p(x, y), vec2(w, h) * unit), unit, color);
        };
        match self {
            Icon::Letter => {
                line(&[(2.0, 13.5), (6.5, 2.5), (11.0, 13.5)]);
                line(&[(3.7, 9.6), (9.3, 9.6)]);
                // One piece has come loose, as in the logo.
                bar(12.0, 2.0, 2.6, 2.6);
                bar(13.2, 6.4, 1.8, 1.8);
            }
            Icon::Tiles => {
                for (x, y) in [(1.5, 1.5), (9.0, 1.5), (1.5, 9.0), (9.0, 9.0)] {
                    bar(x, y, 5.5, 5.5);
                }
            }
            Icon::Sliders => {
                for (y, knob) in [(3.0, 10.5), (8.0, 5.0), (13.0, 9.0)] {
                    line(&[(1.5, y), (14.5, y)]);
                    painter.circle_filled(p(knob, y), 2.3 * unit, color);
                }
            }
            Icon::Play => solid(&[(4.0, 2.0), (13.5, 8.0), (4.0, 14.0)]),
            Icon::Pause => {
                bar(3.5, 2.5, 3.2, 11.0);
                bar(9.3, 2.5, 3.2, 11.0);
            }
            Icon::Next => {
                solid(&[(2.5, 2.5), (10.5, 8.0), (2.5, 13.5)]);
                bar(11.3, 2.5, 2.2, 11.0);
            }
            Icon::Power => {
                let around = |i: i32| {
                    let a = (-55.0 + 290.0 * i as f32 / 24.0).to_radians();
                    (8.0 + 5.8 * a.cos(), 8.8 + 5.8 * a.sin())
                };
                line(&(0..=24).map(around).collect::<Vec<_>>());
                line(&[(8.0, 1.5), (8.0, 7.5)]);
            }
            Icon::Folder => {
                line(&[
                    (1.8, 13.0), (1.8, 3.2), (6.2, 3.2), (7.8, 5.2), (14.2, 5.2), (14.2, 13.0), (1.0, 13.0),
                ]);
            }
            Icon::Plus => {
                line(&[(8.0, 2.5), (8.0, 13.5)]);
                line(&[(2.5, 8.0), (13.5, 8.0)]);
            }
        }
    }
}

fn push(ui: &mut Ui, icon: Option<Icon>, label: &str, kind: Key, min_width: f32, compact: bool) -> Response {
    let enabled = ui.is_enabled();
    let (face, height, size) = match kind {
        Key::Plain => (KEY, 40.0, 15.0),
        Key::Signal => (SIGNAL, 48.0, 17.0),
    };
    // With no words there is only the drawing; the name stays for screen readers and on hover.
    let words = if compact { "" } else { label };
    let galley = ui.painter().layout_no_wrap(words.to_owned(), FontId::proportional(size), INK);
    let room = match icon {
        Some(_) if compact => 14.0,
        Some(_) => 22.0,
        None => 0.0,
    };
    let width = (galley.size().x + room + 28.0).max(min_width).max(height);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let down = enabled && response.is_pointer_button_down_on();
        let lit = motion::toward(ui.ctx(), response.id, enabled && response.hovered(), QUICK);
        let pressed = motion::toward(ui.ctx(), response.id.with("down"), down, 0.1);
        let cap = rect.shrink(1.5 * pressed);
        glass(ui.painter(), cap, 9, face);
        ui.painter().rect_filled(cap, 9.0, white((lit * 26.0) as u8));
        let left = cap.center().x - (galley.size().x + room) / 2.0;
        if let Some(icon) = icon {
            let at = Rect::from_center_size(pos2(left + 7.0, cap.center().y), Vec2::splat(14.0));
            icon.paint(ui.painter(), at, INK);
        }
        let text = pos2(left + room, cap.center().y - galley.size().y / 2.0);
        ui.painter().galley(text + SETTLE, galley, INK);
        focus_ring(ui, &response, rect);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A pane: fill, a hairline around it and a glint along its upper edge.
pub fn glass(painter: &Painter, rect: Rect, radius: u8, fill: Color32) {
    painter.rect(rect, radius, fill, Stroke::new(1.0, LINE), StrokeKind::Inside);
    let inset = radius as f32;
    let top = rect.top() + 0.5;
    painter.hline(rect.left() + inset..=rect.right() - inset, top, Stroke::new(1.0, GLINT));
}

/// The frame of a floating pane.
pub fn pane() -> Frame {
    Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(14)
}

pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    if response.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), 11.0, Stroke::new(2.0, FROST), StrokeKind::Outside);
    }
}

/// The light of the wallpaper behind the glass.
#[derive(Default)]
pub struct Backdrop {
    /// Colour of each patch, linear mean of the picture there.
    light: Vec<[f32; 3]>,
    texture: Option<TextureHandle>,
    drawn: Option<Instant>,
}

impl Backdrop {
    const PATCHES: [usize; 2] = [12, 7];
    const SIZE: [usize; 2] = [48, 28];

    /// Follows the picture slowly, so that nothing behind the controls ever flickers.
    pub fn follow(&mut self, ctx: &Context, image: &ColorImage) {
        if self.drawn.is_some_and(|t| t.elapsed() < Duration::from_millis(120)) {
            return;
        }
        let first = self.light.is_empty();
        self.drawn = Some(Instant::now());
        let [columns, rows] = Self::PATCHES;
        self.light.resize(columns * rows, [0.0; 3]);
        const SAMPLES: usize = 12;
        for (i, light) in self.light.iter_mut().enumerate() {
            let mut sum = [0.0f32; 3];
            for s in 0..SAMPLES * SAMPLES {
                let x = ((i % columns) * SAMPLES + s % SAMPLES) * image.resolution()[0] / (columns * SAMPLES);
                let y = ((i / columns) * SAMPLES + s / SAMPLES) * image.resolution()[1] / (rows * SAMPLES);
                let c = image.pixels()[y * image.resolution()[0] + x];
                sum = [sum[0] + c.r() as f32, sum[1] + c.g() as f32, sum[2] + c.b() as f32];
            }
            let share = if first { 1.0 } else { 0.2 };
            for (l, s) in light.iter_mut().zip(sum) {
                *l += (s / (255 * SAMPLES * SAMPLES) as f32 - *l) * share;
            }
        }
        let blurred = self.blurred();
        match &mut self.texture {
            Some(texture) => texture.set(blurred, TextureOptions::LINEAR),
            None => self.texture = Some(ctx.load_texture("backdrop", blurred, TextureOptions::LINEAR)),
        }
    }

    fn blurred(&self) -> ColorImage {
        let ([columns, rows], [w, h]) = (Self::PATCHES, Self::SIZE);
        // Soft round spots, wide enough to overlap their neighbours' neighbours.
        let spots = |n: usize, size: usize| -> Vec<Vec<f32>> {
            let near = |p: usize, i: usize| {
                let d = (p as f32 + 0.5) * n as f32 / size as f32 - (i as f32 + 0.5);
                (-d * d / 2.4).exp()
            };
            (0..size)
                .map(|p| {
                    let sum: f32 = (0..n).map(|i| near(p, i)).sum();
                    (0..n).map(|i| near(p, i) / sum).collect()
                })
                .collect()
        };
        let (across, down) = (spots(columns, w), spots(rows, h));
        let mut pixels = Vec::with_capacity(w * h);
        for y in &down {
            for x in &across {
                let mut sum = [0.0f32; 3];
                for (light, i) in self.light.iter().zip(0..) {
                    let weight = x[i % columns] * y[i / columns];
                    (0..3).for_each(|c| sum[c] += light[c] * weight);
                }
                // Never brighter than text on it can stand.
                let ground = [GROUND.r(), GROUND.g(), GROUND.b()];
                let [r, g, b] = [0, 1, 2].map(|c| (ground[c] as f32 + 150.0 * (1.0 - (-2.6 * sum[c]).exp())) as u8);
                pixels.push(Color32::from_rgb(r, g, b));
            }
        }
        ColorImage::new([w, h], pixels)
    }

    pub fn paint(&self, ui: &Ui) {
        let all = ui.ctx().content_rect();
        ui.painter().rect_filled(all, 0.0, GROUND);
        if let Some(texture) = &self.texture {
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            ui.painter().image(texture.id(), all, uv, Color32::WHITE);
        }
    }
}

/// A row of keys of which one is held down.
pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, name: &str, value: &mut T, options: &[(T, &str)]) -> bool {
    let before = *value;
    let room = ui.available_rect_before_wrap();
    let all = Rect::from_min_size(room.min, vec2(room.width(), 40.0));
    ui.painter().rect(all, 9, Color32::from_black_alpha(70), Stroke::new(1.0, LINE), StrokeKind::Inside);
    let width = (room.width() / options.len() as f32).floor();
    // The frost slides to what is chosen. It is measured in options, so resizing does not move it.
    let slot = ui.painter().add(Shape::Noop);
    let chosen = options.iter().position(|o| o.0 == *value).unwrap_or(0);
    let at = motion::glide(ui.ctx(), ui.scope_id().with((name, "thumb")), chosen as f32, SLIDE);
    let mut row = ui.new_child(UiBuilder::new().max_rect(all).layout(Layout::left_to_right(Align::Min)));
    {
        let ui = &mut row;
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, (option, label)) in options.iter().enumerate() {
            let selected = *value == *option;
            let (rect, response) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
            let enabled = ui.is_enabled();
            response.widget_info(|| {
                WidgetInfo::selected(Role::RadioButton, enabled, selected, format!("{name}: {label}"))
            });
            if response.clicked() {
                *value = *option;
            }
            let under = (1.0 - (at - i as f32).abs()).max(0.0);
            let text = INK.lerp_to_gamma(ON_FROST, under);
            let painter = ui.painter();
            let hover = motion::toward(ui.ctx(), response.id, response.hovered() && !selected, QUICK);
            painter.rect_filled(rect.shrink(3.0), 6, KEY_LIT.gamma_multiply(hover));
            painter.text(rect.center() + SETTLE, Align2::CENTER_CENTER, label, FontId::proportional(14.0), text);
            focus_ring(ui, &response, rect);
            response.on_hover_cursor(CursorIcon::PointingHand);
        }
    }
    let thumb = Rect::from_min_size(all.min + vec2(at * width, 0.0), vec2(width, all.height()));
    ui.painter().set(slot, Shape::rect_filled(thumb.shrink(3.0), 6, FROST));
    ui.allocate_rect(all, Sense::hover());
    *value != before
}

/// A labelled on/off switch over the full width. True when it was flipped.
pub fn switch(ui: &mut Ui, label: &str, hint: &str, on: bool) -> bool {
    let width = ui.available_width();
    let text = ui.painter().layout(label.to_owned(), body(), INK, width - 60.0);
    let hint = (!hint.is_empty())
        .then(|| ui.painter().layout(hint.to_owned(), small(), MUTED, width - 60.0));
    let hint_height = hint.as_ref().map_or(0.0, |h| h.size().y + 2.0);
    let height = (text.size().y + hint_height + 12.0).max(36.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, label));
    let how = ui.ctx().animate_bool_responsive(response.id, on);
    let painter = ui.painter();
    let top = rect.center().y - (text.size().y + hint_height) / 2.0;
    let line = text.size().y;
    painter.galley(pos2(rect.left(), top), text, INK);
    if let Some(hint) = hint {
        painter.galley(pos2(rect.left(), top + line + 2.0), hint, MUTED);
    }
    let track = Rect::from_center_size(pos2(rect.right() - 23.0, rect.center().y), vec2(44.0, 24.0));
    let edge = if response.hovered() { FROST } else { GLINT };
    painter.rect(track, 12.0, KEY.lerp_to_gamma(FROST, how), Stroke::new(1.0, edge), StrokeKind::Inside);
    let knob = pos2(lerp(track.left() + 12.0..=track.right() - 12.0, how), track.center().y);
    painter.circle_filled(knob, 8.0, INK.lerp_to_gamma(ON_FROST, how));
    focus_ring(ui, &response, rect);
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// A slider under its name and value.
pub fn slider(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    show: impl Fn(f32) -> String,
) -> bool {
    let name = heading(ui, label, &show(*value));
    ui.spacing_mut().slider_width = ui.available_width();
    ui.spacing_mut().interact_size.y = 22.0;
    ui.visuals_mut().selection.bg_fill = FROST;
    let slider = Slider::new(value, range).show_value(false).trailing_fill(true);
    ui.add(slider).labelled_by(name.id).changed()
}

/// The name of a control with its value set in the terminal's own type at the right.
pub fn heading(ui: &mut Ui, label: &str, value: &str) -> Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = 0.0;
        let name = ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(value).font(mono()).color(MUTED));
        });
        name
    })
    .inner
}

/// Colour chips plus a picker for any other colour. True when the colour changed.
pub fn chips(ui: &mut Ui, name: &str, color: &mut [u8; 3], chips: &[([u8; 3], &str)]) -> bool {
    let before = *color;
    heading(ui, name, &format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (chip, label) in chips {
            let (rect, response) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
            let selected = *color == *chip;
            response.widget_info(|| {
                WidgetInfo::selected(Role::RadioButton, true, selected, format!("{name}: {label}"))
            });
            let [r, g, b] = *chip;
            let edge = if selected { Stroke::new(3.0, FROST) } else { Stroke::new(1.0, GLINT) };
            let grown = motion::toward(ui.ctx(), response.id, response.hovered() || selected, QUICK);
            ui.painter().rect(rect.shrink(4.0 - 1.5 * grown), 8.0, Color32::from_rgb(r, g, b), edge, StrokeKind::Outside);
            focus_ring(ui, &response, rect);
            if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(*label).clicked() {
                *color = *chip;
            }
        }
        ui.spacing_mut().interact_size = vec2(44.0, 30.0);
        ui.color_edit_button_srgb(color).on_hover_text("Any other colour");
    });
    *color != before
}

/// The top of a page: its name, a line about it, and what can be done there at the right.
pub fn title(ui: &mut Ui, name: &str, about: &str, actions: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 52.0), Layout::right_to_left(Align::Center), |ui| {
        actions(ui);
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add(Label::new(RichText::new(name).font(FontId::proportional(28.0))).selectable(false));
            ui.add(Label::new(RichText::new(about).font(small()).color(MUTED)).truncate().selectable(false));
        });
    });
}

/// A round status light.
pub fn lamp(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 7.0, color.gamma_multiply(0.25));
    ui.painter().circle_filled(rect.center(), 4.5, color);
}

/// A pane with room around its content.
pub fn panel() -> Frame {
    pane().inner_margin(20)
}

/// A dialog in front of everything else.
pub fn dialog() -> Frame {
    panel().fill(SOLID)
}

/// Draws a picture so that it covers `rect`, cropping what does not fit.
pub fn cover(ui: &Ui, rect: Rect, texture: &TextureHandle, rounding: f32) {
    let size = texture.resolution_vec2();
    let zoom = (rect.width() / size.x).max(rect.height() / size.y);
    let part = rect.size() / (size * zoom);
    let uv = Rect::from_center_size(pos2(0.5, 0.5), part);
    egui::Image::new((texture.id(), size)).uv(uv).corner_radius(rounding).paint_at(ui, rect);
}

pub const SMOOTH: TextureOptions = TextureOptions {
    magnification: TextureFilter::Linear,
    minification: TextureFilter::Linear,
    wrap_mode: TextureWrapMode::ClampToEdge,
    mipmap_mode: Some(TextureFilter::Linear),
};
