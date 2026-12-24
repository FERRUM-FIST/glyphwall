//! A wallpaper running inside the window, drawn by the player's own renderer. The pointer over it
//! does what it would do on the desktop.

use crate::theme;
use eframe::egui::*;
use glyphwall_player::{Live, Pointer, Stage};

pub const SIZE: (u32, u32) = (960, 540);

pub struct View {
    pub live: Live,
    texture: Option<TextureHandle>,
    /// A first picture has been drawn.
    shown: bool,
}

impl View {
    pub fn open(make: impl FnOnce(Stage) -> Result<Live, String>) -> Result<Self, String> {
        let stage = Stage::new(None, SIZE).map_err(|e| e.to_string())?;
        Ok(Self { live: make(stage)?, texture: None, shown: false })
    }

    /// Paints into `rect`; `response` is what senses the pointer there.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, response: &Response, rounding: f32) -> Result<(), String> {
        let pointer = response.hover_pos().or_else(|| response.interact_pointer_pos()).map(|at| Pointer {
            x: ((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0),
            y: ((at.y - rect.top()) / rect.height()).clamp(0.0, 1.0),
            down: response.is_pointer_button_down_on(),
        });
        // A video here would be decoded a second time beside the one on the desktop, so it rests
        // on a still picture until it is pointed at.
        let resting = self.live.is_video() && self.shown && pointer.is_none();
        self.live.play(!resting);
        let drew = self.live.step(pointer)?;
        self.shown |= drew;
        if drew || self.texture.is_none() {
            let pixels = self.live.stage.read().map_err(|e| e.to_string())?;
            let size = [SIZE.0 as usize, SIZE.1 as usize];
            let image = ColorImage::from_rgba_unmultiplied(size, &pixels);
            match &mut self.texture {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => self.texture = Some(ui.ctx().load_texture("live view", image, TextureOptions::LINEAR)),
            }
        }
        if let Some(t) = &self.texture {
            theme::cover(ui, rect, t, rounding);
        }
        if resting {
            let at = rect.right_bottom() - vec2(16.0, 14.0);
            let words = ui.painter().layout_no_wrap("Point at it to play".into(), FontId::proportional(13.0), Color32::WHITE);
            let area = Align2::RIGHT_BOTTOM.anchor_size(at, words.size());
            ui.painter().rect_filled(area.expand2(vec2(8.0, 4.0)), 8.0, Color32::from_black_alpha(170));
            ui.painter().galley(area.min, words, Color32::WHITE);
        }
        if let Some(wait) = self.live.pause_for() {
            ui.ctx().request_repaint_after(wait);
        }
        Ok(())
    }
}
