//! The one window: what is about to happen, the choices, the work, the outcome.

use crate::install::{self, Options, Places, VERSION};
use crate::theme::{self, Backdrop, Key};
use eframe::egui::{self, *};
use glyphwall_core::config::Paths;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

pub const SIZE: [f32; 2] = [760.0, 480.0];

enum Stage {
    Asking,
    Working(Receiver<Result<(), String>>),
    Done,
    Failed(String),
}

pub struct Screen {
    removing: bool,
    folder: String,
    options: Options,
    delete_data: bool,
    places: Arc<Places>,
    stage: Stage,
    logo: Option<TextureHandle>,
    backdrop: Backdrop,
}

impl Screen {
    pub fn new(removing: bool, folder: PathBuf, options: Options, places: Places) -> Self {
        Self {
            removing,
            folder: folder.display().to_string(),
            options,
            delete_data: false,
            places: Arc::new(places),
            stage: Stage::Asking,
            logo: None,
            backdrop: Backdrop::default(),
        }
    }

    fn begin(&mut self, ctx: &Context) {
        let (send, receive) = channel();
        let (removing, options, places) = (self.removing, self.options, self.places.clone());
        let folder = PathBuf::from(self.folder.trim());
        let data = self.delete_data.then(|| Paths::discover().root);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let work = install::stop_wallpaper().and_then(|()| match removing {
                true => install::uninstall(&folder, data.as_deref(), &places),
                false => install::install(&folder, options, &places),
            });
            let _ = send.send(work.map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        self.stage = Stage::Working(receive);
    }

    /// The mark, large, and the warm light it throws on the glass.
    fn light(&mut self, ctx: &Context) -> TextureHandle {
        const SIDE: usize = 256;
        let logo = self.logo.get_or_insert_with(|| {
            let pixels = glyphwall_core::logo::rgba(SIDE, true);
            let image = ColorImage::from_rgba_unmultiplied([SIDE, SIDE], &pixels);
            ctx.load_texture("logo", image, theme::SMOOTH)
        });
        let logo = logo.clone();
        // Amber above, rose below, towards the left where the mark stands.
        let glow = (0..48 * 28)
            .map(|i| {
                let (x, y) = ((i % 48) as f32 / 48.0, (i / 48) as f32 / 28.0);
                let near = |cx: f32, cy: f32| (1.0 - ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() * 1.9).max(0.0);
                let (a, b) = (near(0.12, 0.2), near(0.26, 0.82));
                Color32::from_rgb((200.0 * a + 170.0 * b) as u8, (110.0 * a + 20.0 * b) as u8, (30.0 * a + 70.0 * b) as u8)
            })
            .collect();
        self.backdrop.follow(ctx, &ColorImage::new([48, 28], glow));
        logo
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if let Stage::Working(receive) = &self.stage {
            if let Ok(outcome) = receive.try_recv() {
                self.stage = match outcome {
                    Ok(()) => Stage::Done,
                    Err(e) => Stage::Failed(e),
                };
            }
        }
        let logo = self.light(&ctx);
        self.backdrop.paint(ui);
        let all = ctx.content_rect();

        let left = Rect::from_min_size(all.min, vec2(280.0, all.height()));
        let mark = Rect::from_center_size(left.center() - vec2(0.0, 40.0), Vec2::splat(168.0));
        ui.painter().image(logo.id(), mark, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        let under = |y: f32| pos2(left.center().x, mark.bottom() + y);
        let painter = ui.painter();
        painter.text(under(34.0), Align2::CENTER_CENTER, "GlyphWall", FontId::proportional(34.0), theme::INK);
        painter.text(under(66.0), Align2::CENTER_CENTER, format!("version {VERSION}"), theme::mono(), theme::MUTED);

        let pane = Rect::from_min_max(pos2(left.right(), all.top() + 20.0), all.max - vec2(20.0, 20.0));
        theme::glass(ui.painter(), pane, 14, theme::PANEL);
        let mut inside = ui.new_child(UiBuilder::new().max_rect(pane.shrink(28.0)).layout(Layout::top_down(Align::Min)));
        self.pane(&mut inside);
    }

    fn pane(&mut self, ui: &mut Ui) {
        let heading = |ui: &mut Ui, title: &str, about: &str| {
            ui.label(RichText::new(title).font(FontId::proportional(28.0)));
            ui.label(RichText::new(about).color(theme::MUTED));
            ui.add_space(16.0);
        };
        let width = ui.available_width();
        match &self.stage {
            Stage::Asking => {
                if self.removing {
                    heading(ui, "Remove GlyphWall", "The programs, their shortcuts and the start-up entry go.");
                    ui.label(RichText::new(&self.folder).font(theme::mono()).color(theme::MUTED));
                    ui.add_space(12.0);
                    if theme::switch(
                        ui,
                        "Also delete my wallpapers and settings",
                        "Everything in your GlyphWall data folder. This cannot be undone.",
                        self.delete_data,
                    ) {
                        self.delete_data = !self.delete_data;
                    }
                } else {
                    heading(ui, "Install GlyphWall", "Live wallpapers that stay out of your way. No administrator rights needed.");
                    let label = ui.label("Install to");
                    let edit = TextEdit::singleline(&mut self.folder).font(theme::mono()).margin(vec2(10.0, 8.0));
                    ui.add_sized(vec2(width, 34.0), edit).labelled_by(label.id);
                    ui.add_space(10.0);
                    if theme::switch(ui, "Start with Windows", "The wallpaper is back after you sign in.", self.options.autostart) {
                        self.options.autostart = !self.options.autostart;
                    }
                    if theme::switch(ui, "Desktop shortcut", "", self.options.desktop) {
                        self.options.desktop = !self.options.desktop;
                    }
                }
            }
            Stage::Working(_) => {
                let title = if self.removing { "Removing" } else { "Installing" };
                heading(ui, title, "This takes a few seconds.");
                ui.add(Spinner::new().size(34.0).color(theme::FROST));
            }
            Stage::Done => match self.removing {
                true => heading(ui, "GlyphWall is removed", "Thank you for having tried it."),
                false => heading(
                    ui,
                    "GlyphWall is installed",
                    "It lives in the tray next to the clock, and keeps itself up to date.",
                ),
            },
            Stage::Failed(why) => {
                let why = why.clone();
                heading(ui, "That did not work", &why);
            }
        }
        self.keys(ui);
    }

    /// The buttons along the foot of the pane.
    fn keys(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let close = || ctx.send_viewport_cmd(ViewportCommand::Close);
        ui.with_layout(Layout::right_to_left(Align::Max), |ui| match &self.stage {
            Stage::Asking => {
                let label = if self.removing { "Remove" } else { "Install" };
                let ready = !self.folder.trim().is_empty();
                if ui.add_enabled_ui(ready, |ui| theme::sized_key(ui, label, Key::Signal, 150.0)).inner.clicked() {
                    self.begin(&ctx);
                }
                if theme::key(ui, "Cancel", Key::Plain).clicked() {
                    close();
                }
            }
            Stage::Working(_) => {}
            Stage::Done => {
                if !self.removing && theme::sized_key(ui, "Open GlyphWall", Key::Signal, 180.0).clicked() {
                    open(Path::new(self.folder.trim()));
                    close();
                }
                if theme::key(ui, "Close", Key::Plain).clicked() {
                    // Installed but not opened: the wallpaper starts all the same.
                    if !self.removing {
                        start(Path::new(self.folder.trim()), "glyphwalld.exe");
                    }
                    close();
                }
            }
            Stage::Failed(_) => {
                if theme::key(ui, "Back", Key::Plain).clicked() {
                    self.stage = Stage::Asking;
                }
            }
        });
    }

    fn finished_removing(&self) -> Option<PathBuf> {
        (self.removing && matches!(self.stage, Stage::Done)).then(|| PathBuf::from(self.folder.trim()))
    }
}

fn start(folder: &Path, program: &str) {
    let _ = std::process::Command::new(folder.join(program)).current_dir(folder).spawn();
}

fn open(folder: &Path) {
    start(folder, "glyphwalld.exe");
    start(folder, "glyphwall-ui.exe");
}

struct Window(Screen, Arc<std::sync::Mutex<Option<PathBuf>>>);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.0.ui(ui);
        if let Ok(mut removed) = self.1.lock() {
            *removed = self.0.finished_removing();
        }
    }
}

pub fn run(removing: bool, folder: PathBuf, options: Options, places: Places) -> Result<(), String> {
    glyphwall_win::monitors::enable_dpi_awareness();
    let title = if removing { "Remove GlyphWall" } else { "GlyphWall Setup" };
    let icon = egui::IconData { rgba: glyphwall_core::logo::rgba(64, true), width: 64, height: 64 };
    let window = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(title)
            .with_inner_size(SIZE)
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(icon),
        centered: true,
        ..Default::default()
    };
    let removed = Arc::new(std::sync::Mutex::new(None));
    let told = removed.clone();
    let screen = Screen::new(removing, folder, options, places);
    eframe::run_native(
        title,
        window,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx, glyphwall_win::shell::animations_enabled());
            cc.egui_ctx.send_viewport_cmd(ViewportCommand::SetTheme(egui::SystemTheme::Dark));
            Ok(Box::new(Window(screen, told)))
        }),
    )
    .map_err(|e| format!("The window could not be opened.\n\n{e}"))?;
    // Only once the window is gone may the uninstaller delete itself.
    let removed = removed.lock().ok().and_then(|mut r| r.take());
    match removed {
        Some(folder) => install::remove_self(&folder).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;

    /// Draws every face of the window; `GLYPHWALL_SHOTS=folder` saves them.
    #[test]
    fn shows_its_choices_and_outcomes() {
        for (name, removing, stage) in [
            ("setup", false, None),
            ("setup-done", false, Some(Stage::Done)),
            ("setup-remove", true, None),
        ] {
            let places = Places { start_menu: "x".into(), desktop: "x".into(), registry: "x".into() };
            let options = Options { autostart: true, desktop: true };
            let folder = PathBuf::from(r"C:\Users\You\AppData\Local\Programs\GlyphWall");
            let mut screen = Screen::new(removing, folder, options, places);
            if let Some(stage) = stage {
                screen.stage = stage;
            }
            let shots = std::env::var_os("GLYPHWALL_SHOTS");
            let mut builder = egui_kittest::Harness::builder().with_size(Vec2::from(SIZE));
            if shots.is_some() {
                builder = builder.wgpu();
            }
            let mut set_up = false;
            let mut window = builder.build_ui_state(
                move |ui, screen: &mut Screen| {
                    if !set_up {
                        theme::install(ui.ctx(), false);
                        set_up = true;
                        return;
                    }
                    screen.ui(ui);
                },
                screen,
            );
            window.run_steps(4);
            window.get_by_label(if name == "setup-done" { "Open GlyphWall" } else { "Cancel" });
            if let Some(folder) = shots {
                window.render().unwrap().save(Path::new(&folder).join(format!("{name}.png"))).unwrap();
            }
        }
    }
}
