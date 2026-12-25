//! How the wallpaper behaves on the desktop.

use crate::app::App;
use crate::link::{Order, Snapshot};
use crate::theme::{self, Key};
use eframe::egui::{self, *};
use glyphwall_core::config::{app_name, Config, Wallpaper};
use glyphwall_core::effect::EFFECT_PAUSES;
use glyphwall_core::mouse::{Mouse, COLORS};
use glyphwall_core::{playlist, Effect, Hotkey, BUILTINS, CELL_SIZES, FPS_CAPS};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Pause,
    Next,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    General,
    Look,
    Mouse,
    Breaking,
    Playlist,
    Resting,
    Keys,
}

impl Section {
    /// Name and the line under it.
    pub const ALL: [(Section, &'static str, &'static str); 7] = [
        (Section::General, "General", "Starting, frame rate and what it costs right now."),
        (Section::Look, "Wallpapers", "How the built-in wallpapers are drawn."),
        (Section::Mouse, "Mouse effects", "What happens where the pointer is."),
        (Section::Breaking, "Break apart", "The wallpaper falling to letters and rebuilding itself."),
        (Section::Playlist, "Playlist", "Another wallpaper every so often."),
        (Section::Resting, "Pausing", "When the wallpaper rests by itself."),
        (Section::Keys, "Shortcuts", "Keys that work in every program."),
    ];
}

impl App {
    pub fn settings_page(&mut self, ui: &mut Ui, now: &Snapshot) {
        Frame::new().inner_margin(Margin { left: 24, right: 12, top: 18, bottom: 0 }).show(ui, |ui| {
            theme::title(ui, "Settings", "Changes apply at once.", |_| {});
            ui.add_space(12.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 20.0;
                let list = vec2(170.0, ui.available_height());
                ui.allocate_ui_with_layout(list, Layout::top_down(Align::Min), |ui| {
                    ui.set_width(list.x);
                    self.sections(ui);
                });
                ui.vertical(|ui| {
                    ScrollArea::vertical().id_salt(self.section as u8).auto_shrink(false).show(ui, |ui| {
                        ui.set_max_width((ui.available_width() - 12.0).min(640.0));
                        ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
                        self.section_body(ui, now);
                        ui.add_space(24.0);
                    });
                });
            });
        });
    }

    fn sections(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 4.0;
        for (section, name, _) in Section::ALL {
            let selected = self.section == section;
            let (rect, item) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
            item.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, name));
            let hover = crate::motion::toward(ui.ctx(), item.id, item.hovered(), crate::motion::QUICK);
            let here = crate::motion::toward(ui.ctx(), item.id.with("here"), selected, crate::motion::SLIDE);
            ui.painter().rect_filled(rect, 9.0, theme::KEY.gamma_multiply(hover.max(here)));
            // A short bar marks the section, and grows as it is chosen.
            let mark = Rect::from_center_size(pos2(rect.left() + 3.0, rect.center().y), vec2(3.0, 20.0 * here));
            ui.painter().rect_filled(mark, 2.0, theme::FROST);
            let ink = theme::MUTED.lerp_to_gamma(theme::INK, here.max(hover));
            let spot = rect.left_center() + vec2(16.0, 0.0) + theme::SETTLE;
            ui.painter().text(spot, Align2::LEFT_CENTER, name, theme::body(), ink);
            theme::focus_ring(ui, &item, rect);
            if item.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.section = section;
                self.recording = None;
            }
        }
    }

    fn section_body(&mut self, ui: &mut Ui, now: &Snapshot) {
        let (name, about) = Section::ALL
            .iter()
            .find(|s| s.0 == self.section)
            .map_or(("", ""), |s| (s.1, s.2));
        section(ui, name, |ui| {
            note(ui, about);
            ui.add_space(6.0);
            match self.section {
                Section::General => self.desktop_settings(ui, now),
                Section::Look => self.builtin_settings(ui, &now.config),
                Section::Mouse => self.cursor_settings(ui, &now.config),
                Section::Breaking => {
                    self.effect_settings(ui, &now.config);
                    if now.running && theme::key(ui, "Show it on the desktop", Key::Plain).clicked() {
                        self.link.order(Order::PlayEffect);
                    }
                }
                Section::Playlist => self.playlist_settings(ui, now),
                Section::Resting => self.pause_settings(ui, &now.config),
                Section::Keys => self.shortcut_settings(ui, now),
            }
        });
        if self.section == Section::General {
            facts(ui, now);
        }
    }

    fn desktop_settings(&mut self, ui: &mut Ui, now: &Snapshot) {
        let hint = "The wallpaper appears when you sign in.";
        if theme::switch(ui, "Start with Windows", hint, now.autostart) {
            self.link.order(Order::Autostart(!now.autostart));
        }
        theme::heading(ui, "Highest frame rate", &format!("{} FPS", now.config.fps));
        let mut fps = now.config.fps;
        let caps = FPS_CAPS.map(|cap| (cap, cap.to_string()));
        let caps: Vec<(u32, &str)> = caps.iter().map(|(cap, label)| (*cap, label.as_str())).collect();
        if theme::choice(ui, "Highest frame rate", &mut fps, &caps) {
            self.link.change(move |c| c.fps = fps);
        }
        note(ui, "Lower rates save power. Pictures that do not move cost nothing either way.");
        ui.label("Hide desktop icons when you are away");
        let mut away = now.config.hide_icons_minutes;
        let times = [(0, "Never"), (1, "1 min"), (5, "5 min"), (15, "15 min")];
        if theme::choice(ui, "Hide desktop icons when you are away", &mut away, &times) {
            self.link.change(move |c| c.hide_icons_minutes = away);
        }
        if now.screens.len() > 1 {
            let hint = "One copy across them all, not one on each.";
            if theme::switch(ui, "Stretch pictures and videos across screens", hint, now.config.stretch) {
                self.link.change(|c| c.stretch ^= true);
            }
        }
    }

    /// Also part of the controls on the Create page.
    pub fn effect_settings(&mut self, ui: &mut Ui, config: &Config) {
        let mut effect = config.effect;
        let label = ui.label("How");
        ComboBox::from_id_salt("effect")
            .selected_text(effect.label())
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for (option, _, label) in Effect::ALL {
                    ui.selectable_value(&mut effect, option, label);
                }
            })
            .response
            .labelled_by(label.id);
        if effect != config.effect {
            self.link.change(move |c| c.effect = effect);
            self.engine.burst(effect, config.effect_color);
        }
        ui.add_enabled_ui(effect != Effect::Off, |ui| {
            let mut secs = config.effect_secs;
            let own = format!("{secs} seconds");
            let current = EFFECT_PAUSES.iter().find(|(s, _)| *s == secs).map_or(own.as_str(), |(_, l)| l);
            let label = ui.label("How often");
            ComboBox::from_id_salt("effect pause")
                .selected_text(current)
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (option, label) in EFFECT_PAUSES {
                        ui.selectable_value(&mut secs, option, label);
                    }
                })
                .response
                .labelled_by(label.id);
            if secs != config.effect_secs {
                self.link.change(move |c| c.effect_secs = secs);
            }
            if let Some(color) = color_choice(ui, "Effect colour", config.effect_color, 0xff3b30) {
                self.link.change(move |c| c.effect_color = color);
                self.engine.burst(effect, color);
            }
        });
    }

    fn pause_settings(&mut self, ui: &mut Ui, config: &Config) {
        let r = config.rules;
        if theme::switch(ui, "While a game or video fills the screen", "", r.fullscreen) {
            self.link.change(|c| c.rules.fullscreen ^= true);
        }
        if theme::switch(ui, "While windows cover the desktop", "", r.occluded) {
            self.link.change(|c| c.rules.occluded ^= true);
        }
        if theme::switch(ui, "While battery saver is on", "", r.battery_saver) {
            self.link.change(|c| c.rules.battery_saver ^= true);
        }
        if theme::switch(ui, "During remote desktop sessions", "", r.remote) {
            self.link.change(|c| c.rules.remote ^= true);
        }
        if theme::switch(ui, "While something else plays sound", "Music, a call or a video.", config.pause_sound) {
            self.link.change(|c| c.pause_sound ^= true);
        }
        ui.label("While one of these programs is in front");
        for name in &config.pause_apps {
            ui.horizontal(|ui| {
                if theme::key(ui, "Remove", Key::Plain).clicked() {
                    let gone = name.clone();
                    self.link.change(move |c| c.pause_apps.retain(|a| *a != gone));
                }
                ui.label(name);
            });
        }
        ui.horizontal(|ui| {
            let field = TextEdit::singleline(&mut self.new_app).hint_text("game.exe").desired_width(200.0);
            let entered = ui.add(field).lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if theme::key(ui, "Add program", Key::Plain).clicked() || entered {
                if let Some(name) = app_name(&self.new_app) {
                    self.new_app.clear();
                    self.link.change(move |c| {
                        if !c.pause_apps.contains(&name) {
                            c.pause_apps.push(name);
                        }
                    });
                }
            }
        });
    }

    fn playlist_settings(&mut self, ui: &mut Ui, now: &Snapshot) {
        let config = &now.config;
        ui.label("Change every");
        let mut minutes = config.playlist_minutes;
        if theme::choice(ui, "Change every", &mut minutes, &playlist::PAUSES) {
            self.link.change(move |c| c.playlist_minutes = minutes);
        }
        if theme::switch(ui, "Shuffle", "In no particular order.", config.playlist_shuffle) {
            self.link.change(|c| c.playlist_shuffle ^= true);
        }
        note(ui, "A covered desktop waits its turn. Switch off what should stay out.");
        let built_in = BUILTINS.iter().map(|(id, _)| Wallpaper::Builtin(id));
        let all: Vec<Wallpaper> = built_in.chain(now.files.iter().cloned().map(Wallpaper::File)).collect();
        for wallpaper in &all {
            let taking_part = config.playlist.is_empty() || config.playlist.contains(wallpaper);
            if theme::switch(ui, &wallpaper.name(), "", taking_part) {
                let list = toggled(&config.playlist, &all, wallpaper);
                self.link.change(move |c| c.playlist = list);
            }
        }
    }

    fn shortcut_settings(&mut self, ui: &mut Ui, now: &Snapshot) {
        let on = now.config.hotkeys;
        if theme::switch(ui, "Shortcuts that work in every program", "", on) {
            self.link.change(|c| c.hotkeys ^= true);
        }
        ui.add_enabled_ui(on, |ui| {
            let keys = [
                (Shortcut::Pause, "Pause or continue", now.config.hotkey_pause),
                (Shortcut::Next, "Next wallpaper", now.config.hotkey_next),
            ];
            for (which, label, hotkey) in keys {
                self.shortcut(ui, which, label, hotkey);
            }
        });
        if now.get("hotkeys").contains("used by another program") {
            ui.colored_label(theme::LAMP_WAIT, "One of them is already used by another program.");
        }
    }

    fn shortcut(&mut self, ui: &mut Ui, which: Shortcut, label: &str, hotkey: Option<Hotkey>) {
        ui.horizontal(|ui| {
            ui.label(label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let waiting = self.recording == Some(which);
                let text = match (waiting, hotkey) {
                    (true, _) => "Press the new keys".to_owned(),
                    (false, Some(hotkey)) => hotkey.to_string(),
                    (false, None) => "None".to_owned(),
                };
                let button = theme::sized_key(ui, &text, Key::Plain, 190.0)
                    .on_hover_text("Click, then press the keys. Delete removes the shortcut, Esc keeps it.");
                if button.clicked() {
                    self.recording = (!waiting).then_some(which);
                }
            });
        });
        if self.recording != Some(which) {
            return;
        }
        let pressed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, modifiers)) = pressed else { return };
        let chosen = match key {
            egui::Key::Escape => {
                self.recording = None;
                return;
            }
            egui::Key::Delete | egui::Key::Backspace => None,
            _ => {
                let Some(hotkey) = hotkey_from(key, modifiers) else {
                    self.say(Err("A shortcut needs Ctrl, Alt or Shift together with a letter, a digit or an F key.".into()));
                    return;
                };
                Some(hotkey)
            }
        };
        self.recording = None;
        self.link.change(move |c| match which {
            Shortcut::Pause => c.hotkey_pause = chosen,
            Shortcut::Next => c.hotkey_next = chosen,
        });
    }

    fn builtin_settings(&mut self, ui: &mut Ui, config: &Config) {
        ui.label("Drawn with");
        let mut letters = config.letters;
        let styles = [(true, "ASCII letters"), (false, "Dots and katakana")];
        if theme::choice(ui, "Drawn with", &mut letters, &styles) {
            self.link.change(move |c| c.letters = letters);
            self.cards.clear();
        }
        theme::heading(ui, "Character size", &format!("{} px", config.cell_px));
        let mut size = config.cell_px;
        let short = ["XS", "S", "M", "L", "XL"];
        let sizes: Vec<(u16, &str)> = CELL_SIZES.iter().zip(short).map(|(s, l)| (s.0, l)).collect();
        if theme::choice(ui, "Character size", &mut size, &sizes) {
            self.link.change(move |c| c.cell_px = size);
        }
        let mut one = config.tint.is_some();
        ui.label("Colours");
        let changed = theme::choice(ui, "Colours", &mut one, &[(false, "As designed"), (true, "One colour")]);
        let [_, r, g, b] = config.tint.unwrap_or(0x48_ff82).to_be_bytes();
        let mut color = [r, g, b];
        let recolored = one && theme::chips(ui, "Colour", &mut color, &crate::create::INKS);
        if changed || recolored {
            let tint = one.then(|| u32::from_be_bytes([0, color[0], color[1], color[2]]));
            self.link.change(move |c| c.tint = tint);
            self.cards.clear();
        }
    }

    fn cursor_settings(&mut self, ui: &mut Ui, config: &Config) {
        let mut mouse = config.mouse;
        let label = ui.label("At the pointer");
        ComboBox::from_id_salt("mouse")
            .selected_text(mouse.label())
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for (option, _, label) in Mouse::ALL {
                    ui.selectable_value(&mut mouse, option, label);
                }
            })
            .response
            .labelled_by(label.id);
        if mouse != config.mouse {
            self.link.change(move |c| c.mouse = mouse);
        }
        note(ui, hint(mouse));
        ui.add_enabled_ui(!matches!(mouse, Mouse::Off | Mouse::Depth), |ui| {
            if let Some(color) = color_choice(ui, "Mouse colour", config.mouse_color, 0x40e0ff) {
                self.link.change(move |c| c.mouse_color = color);
            }
        });
    }
}

/// The playlist with one wallpaper switched the other way. An empty list stands for everything, so
/// a list that holds everything again becomes empty; and the last one cannot be switched off.
fn toggled(list: &[Wallpaper], all: &[Wallpaper], wallpaper: &Wallpaper) -> Vec<Wallpaper> {
    let mut next = if list.is_empty() { all.to_vec() } else { list.to_vec() };
    match next.iter().position(|w| w == wallpaper) {
        Some(_) if next.len() == 1 => {}
        Some(at) => {
            next.remove(at);
        }
        None => next.push(wallpaper.clone()),
    }
    if all.iter().all(|w| next.contains(w)) {
        next.clear();
    }
    next
}

fn hint(mouse: Mouse) -> &'static str {
    match mouse {
        Mouse::All => "The scene shifts a little, glows and makes waves where you move.",
        Mouse::Spotlight => "A light follows the pointer.",
        Mouse::Ripples => "Quick movements send rings across the screen.",
        Mouse::Trail => "A tail of light follows where the pointer has just been.",
        Mouse::Scatter => "Letters under the pointer break loose and churn.",
        Mouse::Depth => "The scene only shifts a little, as if it had depth.",
        Mouse::Off => "The wallpaper ignores the mouse.",
    }
}

/// Automatic or one colour; `Some` with the new choice when it changed.
fn color_choice(ui: &mut Ui, name: &str, chosen: Option<u32>, first: u32) -> Option<Option<u32>> {
    ui.label(name);
    let mut one = chosen.is_some();
    let switched = theme::choice(ui, name, &mut one, &[(false, "Automatic"), (true, "One colour")]);
    let [_, r, g, b] = chosen.unwrap_or(first).to_be_bytes();
    let mut color = [r, g, b];
    let chips: Vec<([u8; 3], &str)> = COLORS
        .iter()
        .map(|(rgb, label)| {
            let [_, r, g, b] = rgb.to_be_bytes();
            ([r, g, b], *label)
        })
        .collect();
    let here = crate::motion::toward(ui.ctx(), ui.scope_id().with((name, "chips")), one, crate::motion::ARRIVE);
    let recolored = one
        && ui.scope(|ui| {
            ui.multiply_opacity(here);
            theme::chips(ui, "Which colour", &mut color, &chips)
        })
        .inner;
    (switched || recolored).then(|| one.then(|| u32::from_be_bytes([0, color[0], color[1], color[2]])))
}

fn hotkey_from(key: egui::Key, m: Modifiers) -> Option<Hotkey> {
    let mut text = String::new();
    for (on, name) in [(m.ctrl, "ctrl+"), (m.alt, "alt+"), (m.shift, "shift+")] {
        if on {
            text.push_str(name);
        }
    }
    Hotkey::parse(&(text + &key.name().to_ascii_lowercase()))
}

fn section(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    theme::panel().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).size(18.0));
        ui.add_space(2.0);
        content(ui);
    });
    ui.add_space(8.0);
}

pub fn note(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::small()).color(theme::MUTED));
}

fn facts(ui: &mut Ui, now: &Snapshot) {
    section(ui, "Right now", |ui| {
        if !now.running {
            ui.label("No wallpaper is running.");
            return;
        }
        let rows = [
            ("Frame rate", format!("{} of {} FPS", now.get("fps"), now.get("fps_cap"))),
            ("Memory", format!("{} MB", now.get("private_bytes_mb"))),
            ("Graphics memory, about", format!("{} MB", now.get("estimated_vram_mb"))),
            ("Graphics card", now.get("gpu").to_owned()),
        ];
        for (name, value) in rows {
            theme::heading(ui, name, &value);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_wallpapers_in_and_out_of_the_playlist() {
        let all: Vec<Wallpaper> = ["a", "b", "c"].map(|n| Wallpaper::File(n.into())).to_vec();
        let without_b = toggled(&[], &all, &all[1]);
        assert_eq!(without_b, [all[0].clone(), all[2].clone()]);
        assert_eq!(toggled(&without_b, &all, &all[1]), []);
        assert_eq!(toggled(&all[..1], &all, &all[0]), all[..1]);
    }

    #[test]
    fn pressed_keys_become_shortcuts() {
        let three = Modifiers { ctrl: true, alt: true, shift: true, ..Default::default() };
        let hotkey = |key, m| hotkey_from(key, m).map(|h| h.to_string());
        assert_eq!(hotkey(egui::Key::P, three).as_deref(), Some("Ctrl+Alt+Shift+P"));
        assert!(hotkey(egui::Key::F9, Modifiers { alt: true, ..Default::default() }).is_some());
        assert!(hotkey(egui::Key::Num7, three).is_some());
        assert_eq!(hotkey(egui::Key::P, Modifiers::default()), None);
        assert_eq!(hotkey(egui::Key::Comma, three), None);
    }
}
