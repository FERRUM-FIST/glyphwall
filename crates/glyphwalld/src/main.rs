//! The always-on wallpaper process. It never decodes images or video: it plays `.gwall` files and
//! built-in shaders, and spends the rest of its life asleep.
#![windows_subsystem = "windows"]

mod add;
mod app;
mod args;
mod log;
mod menu;
mod plain;

use app::App;
use args::{Args, Mode};
use glyphwall_core::config::{Config, Paths};
use glyphwall_win::events::Controller;
use glyphwall_win::{desktop, ipc, monitors, process, tray};
use std::process::ExitCode;
use std::time::Duration;

fn main() -> ExitCode {
    let args = match Args::parse(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            log::write(&format!("bad arguments: {e}"));
            return ExitCode::from(2);
        }
    };
    match args.mode {
        Mode::Guard(pid) => {
            if !process::wait_for_exit(pid) {
                log::write("the daemon ended unexpectedly; restoring the desktop");
                desktop::restore();
            }
            ExitCode::SUCCESS
        }
        Mode::Pick => {
            pick();
            ExitCode::SUCCESS
        }
        Mode::Add { style, file } => {
            add::run(style, file);
            ExitCode::SUCCESS
        }
        Mode::Run => run(args),
    }
}

/// Shows the file dialog in a short-lived process, so the shell extensions it loads never end up in
/// the daemon's memory.
fn pick() {
    monitors::enable_dpi_awareness();
    let library = Paths::discover().library();
    let filter = "Wallpapers\0*.gwall;*.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp;*.mp4;*.m4v;*.mov;*.mkv;*.webm;*.avi;*.wmv\0\0";
    if let Some(path) = tray::pick_file("Choose a wallpaper", filter, Some(&library)) {
        let _ = ipc::request(&format!("set {}", path.display()), Duration::from_secs(5));
    }
}

fn run(args: Args) -> ExitCode {
    let Some(_instance) = process::SingleInstance::acquire("GlyphWallDaemon") else {
        // Someone is already on duty: hand over whatever was asked for.
        for command in args.as_commands() {
            let _ = ipc::request(&command, Duration::from_secs(5));
        }
        return ExitCode::SUCCESS;
    };
    monitors::enable_dpi_awareness();
    process::enter_efficiency_mode();
    log::rotate();

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        desktop::emergency_teardown();
        log::write(&format!("panic: {info}"));
        default_hook(info);
    }));
    // Covers what a panic hook cannot: TerminateProcess and faults inside drivers.
    if args.guard {
        if let Err(e) = process::spawn_guard() {
            log::write(&format!("crash guard not started: {e}"));
        }
    }

    let paths = Paths::discover();
    let (mut config, problems) = Config::load(&paths.config());
    for p in problems {
        log::write(&format!("config.ini {p}"));
    }
    args.apply(&mut config);

    let controller = match Controller::new() {
        Ok(c) => c,
        Err(e) => {
            log::write(&format!("startup failed: {e}"));
            return ExitCode::FAILURE;
        }
    };
    let mut app = App::new(&controller, paths, config, args.tray);
    app.run(&controller);
    ExitCode::SUCCESS
}
