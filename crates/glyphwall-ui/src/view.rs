//! A wallpaper running inside the window, drawn by the player's own renderer. The pointer over it
//! does what it would do on the desktop.

use crate::theme;
use eframe::egui::*;
use glyphwall_player::{Live, Pointer, Stage};

pub const SIZE: (u32, u32) = (960, 540);

pub struct View {
    pub live: Live,
    texture: Option<TextureHandle>,
}

impl View {
    pub fn open(make: impl FnOnce(Stage) -> Result<Live, String>) -> Result<Self, String> {
        let stage = Stage::new(None, SIZE).map_err(|e| e.to_string())?;
        Ok(Self { live: make(stage)?, texture: None })
    }

    /// Paints into `rect`; `response` is what senses the pointer there.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, response: &Response, rounding: f32) -> Result<(), String> {
        let pointer = response.hover_pos().or_else(|| response.interact_pointer_pos()).map(|at| Pointer {
            x: ((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0),
            y: ((at.y - rect.top()) / rect.height()).clamp(0.0, 1.0),
            down: response.is_pointer_button_down_on(),
        });
        if self.live.step(pointer)? || self.texture.is_none() {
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
        if let Some(wait) = self.live.pause_for() {
            ui.ctx().request_repaint_after(wait);
        }
        Ok(())
    }
}
