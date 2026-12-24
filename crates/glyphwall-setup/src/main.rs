//! The GlyphWall installer, and as `uninstall.exe` its remover, dressed like the app.
//!
//! `[--quiet] [--uninstall] [--dir FOLDER] [--no-autostart] [--no-desktop]`
#![windows_subsystem = "windows"]

mod install;
mod screen;
mod shortcut;
// The window of the app and this one share their look. Not every control of it is used here.
#[allow(dead_code)]
#[path = "../../glyphwall-ui/src/motion.rs"]
mod motion;
#[allow(dead_code)]
#[path = "../../glyphwall-ui/src/theme.rs"]
mod theme;

use install::{Options, Places};
use std::path::PathBuf;
use std::process::ExitCode;

struct Args {
    quiet: bool,
    uninstall: bool,
    folder: Option<PathBuf>,
    options: Options,
}

fn parse(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<Args, String> {
    let mut out = Args {
        quiet: false,
        uninstall: false,
        folder: None,
        options: Options { autostart: true, desktop: true },
    };
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--quiet") => out.quiet = true,
            Some("--uninstall") => out.uninstall = true,
            Some("--no-autostart") => out.options.autostart = false,
            Some("--no-desktop") => out.options.desktop = false,
            Some("--dir") => {
                out.folder = Some(args.next().ok_or("--dir needs a folder")?.into());
            }
            _ => return Err(format!("Unknown option {}", arg.to_string_lossy())),
        }
    }
    Ok(out)
}

fn main() -> ExitCode {
    let args = match parse(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            glyphwall_win::tray::show_error(&e);
            return ExitCode::from(2);
        }
    };
    let places = Places::real();
    // The remover works on the folder it lies in.
    let own = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from));
    let folder = args.folder.clone().or_else(|| match args.uninstall {
        true => own,
        false => install::previous_folder(&places),
    });
    let folder = folder.unwrap_or_else(install::default_folder);
    let result = match args.quiet {
        true => quiet(&args, &folder, &places),
        false => screen::run(args.uninstall, folder, args.options, places),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if !args.quiet {
                glyphwall_win::tray::show_error(&e);
            }
            ExitCode::FAILURE
        }
    }
}

fn quiet(args: &Args, folder: &std::path::Path, places: &Places) -> Result<(), String> {
    install::stop_wallpaper().map_err(|e| e.to_string())?;
    if args.uninstall {
        install::uninstall(folder, None, places).and_then(|()| install::remove_self(folder))
    } else {
        install::install(folder, args.options, places)
    }
    .map_err(|e| e.to_string())
}
