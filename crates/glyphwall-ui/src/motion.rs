//! The window's movement. All of it eases out, can be turned around half way, asks for frames only
//! while it runs, and is gone when Windows is set to show no animations.

use eframe::egui::{Context, Id};

/// Hovers and presses.
pub const QUICK: f32 = 0.14;
/// A highlight sliding to what was chosen.
pub const SLIDE: f32 = 0.24;
/// A page or a card arriving.
pub const ARRIVE: f32 = 0.28;

pub fn on(ctx: &Context) -> bool {
    ctx.global_style().animation_time > 0.0
}

pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

#[derive(Clone, Copy)]
struct Glide {
    from: f32,
    to: f32,
    start: f64,
}

impl Glide {
    fn at(&self, now: f64, secs: f32) -> f32 {
        self.from + (self.to - self.from) * ease_out(((now - self.start) / secs as f64) as f32)
    }
}

/// Follows `target`. A new target is headed for from wherever the value is at that moment.
pub fn glide(ctx: &Context, id: Id, target: f32, secs: f32) -> f32 {
    if !on(ctx) {
        return target;
    }
    let now = ctx.input(|i| i.time);
    let settled = Glide { from: target, to: target, start: f64::NEG_INFINITY };
    let mut glide = ctx.data_mut(|d| d.get_temp::<Glide>(id)).unwrap_or(settled);
    if glide.to != target {
        glide = Glide { from: glide.at(now, secs), to: target, start: now };
    }
    ctx.data_mut(|d| d.insert_temp(id, glide));
    if now - glide.start < secs as f64 {
        ctx.request_repaint();
    }
    glide.at(now, secs)
}

/// 0 to 1 while something is so, and back again.
pub fn toward(ctx: &Context, id: Id, so: bool, secs: f32) -> f32 {
    glide(ctx, id, if so { 1.0 } else { 0.0 }, secs)
}

/// How far something that appeared at `since` has arrived, `delay` seconds after that.
pub fn arrival(ctx: &Context, since: f64, delay: f32) -> f32 {
    if !on(ctx) {
        return 1.0;
    }
    let age = (ctx.input(|i| i.time) - since) as f32 - delay;
    if age < ARRIVE {
        ctx.request_repaint();
    }
    ease_out(age / ARRIVE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::RawInput;

    #[test]
    fn values_ease_there_turn_around_and_stand_still_without_animations() {
        let ctx = Context::default();
        let id = Id::unique("value");
        let at = |time: f64, target: f32| {
            let mut value = 0.0;
            let input = RawInput { time: Some(time), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| value = glide(ui.ctx(), id, target, 1.0));
            out.textures_delta.clear();
            let wait = out.viewport_output.values().next().map(|v| v.repaint_delay);
            (value, wait.is_some_and(|d| d.is_zero()))
        };
        assert_eq!(at(0.0, 0.0).0, 0.0);
        assert_eq!(at(1.0, 1.0).0, 0.0);
        let (half, again) = at(1.5, 1.0);
        assert!(half > 0.5 && half < 1.0 && again, "eases out: {half}");
        // Turned back half way: no jump.
        assert_eq!(at(1.5, 0.0).0, half);
        assert_eq!(at(3.0, 0.0).0, 0.0);
        ctx.all_styles_mut(|s| s.animation_time = 0.0);
        assert_eq!(at(3.1, 1.0).0, 1.0);
    }
}
