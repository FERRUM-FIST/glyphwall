//! The GlyphWall window. Closing it leaves the wallpaper running; nothing in here is needed for that.
#![windows_subsystem = "windows"]

mod app;
mod bundle;
mod create;
mod editor;
mod engine;
mod library;
mod link;
mod looks;
mod motion;
mod online;
mod sample;
mod search;
mod settings;
mod topbar;
#[cfg(test)]
mod tests;
mod theme;
mod view;
mod workshop;

use app::{App, Page};
use eframe::egui;
use glyphwall_core::config::Paths;
use glyphwall_win::process::SingleInstance;
use glyphwall_win::{monitors, shell, tray};
use looks::Screen;
use std::path::PathBuf;
use std::process::ExitCode;

const TITLE: &str = "GlyphWall";

struct Window(App);

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.0.update(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.0.ui(ui);
    }
}

/// `glyphwall-ui [--page create|library|settings] [--background] [FILE]`
struct Args {
    page: Page,
    /// Open without taking the keyboard away from the program in front.
    background: bool,
    file: Option<PathBuf>,
}

fn parse(args: impl Iterator<Item = std::ffi::OsString>) -> Result<Args, String> {
    let mut out = Args { page: Page::Library, background: false, file: None };
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--background") => out.background = true,
            Some("--page") => {
                let name = args.next().unwrap_or_default();
                let page = Page::ALL.iter().find(|(_, _, label)| name.eq_ignore_ascii_case(label));
                out.page = page.ok_or(format!("There is no page called {name:?}."))?.0;
            }
            Some(other) if other.starts_with("--") => return Err(format!("Unknown option {other}")),
            _ => out.file = Some(std::path::absolute(&arg).map_err(|e| e.to_string())?),
        }
    }
    Ok(out)
}

fn main() -> ExitCode {
    let args = match parse(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            tray::show_error(&e);
            return ExitCode::from(2);
        }
    };
    let first = SingleInstance::acquire("GlyphWallWindow");
    // A second start shows the window that is already open, unless it brings a file along.
    if first.is_none() && args.file.is_none() {
        // Two clicks on the tray start two at once, so give the first a moment to show its window.
        for _ in 0..50 {
            if shell::focus_window(TITLE) {
                return ExitCode::SUCCESS;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    monitors::enable_dpi_awareness();
    let monitors = monitors::all();
    let main_one = monitors.iter().find(|m| m.rect.left == 0 && m.rect.top == 0).or(monitors.first());
    let screen = main_one.map_or(Screen { size: (1920, 1080), scale: 1.0 }, |m| Screen {
        size: (m.rect.width() as u32, m.rect.height() as u32),
        scale: m.scale,
    });
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([1000.0, 640.0])
            .with_active(!args.background)
            .with_icon(icon()),
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            let daemon = Box::new(link::Installed);
            let animations = shell::animations_enabled();
            // A dark title bar, whatever Windows itself is set to.
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
            let mut app = App::new(&cc.egui_ctx, Paths::discover(), daemon, screen, animations);
            app.page = args.page;
            if let Some(file) = args.file {
                app.receive(file);
            }
            Ok(Box::new(Window(app)))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tray::show_error(&format!("The window could not be opened.\n\n{e}"));
            ExitCode::FAILURE
        }
    }
}

fn icon() -> egui::IconData {
    const SIZE: usize = 64;
    egui::IconData { rgba: glyphwall_core::logo::rgba(SIZE, true), width: SIZE as u32, height: SIZE as u32 }
}
