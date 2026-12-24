//! Command line of `glyphwalld`. Small enough not to justify a parser dependency in the daemon.

use glyphwall_core::config::{parse_fps, Config, Wallpaper};
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    Run,
    /// Watch the given process and clean up after a crash.
    Guard(u32),
    /// Show the file dialog and forward the choice.
    Pick,
    /// Convert a picture or video in one of `add::STYLES`; asks for the file if none is given.
    Add { style: usize, file: Option<PathBuf> },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    pub mode: Mode,
    pub tray: bool,
    pub guard: bool,
    pub wallpaper: Option<Wallpaper>,
    pub fps: Option<u32>,
}

impl Args {
    pub fn parse(args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut out = Self { mode: Mode::Run, tray: true, guard: true, wallpaper: None, fps: None };
        let mut args = args.map(|a| a.to_string_lossy().into_owned());
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or(format!("{arg} needs a value"));
            match arg.as_str() {
                "--no-tray" => out.tray = false,
                "--no-guard" => out.guard = false,
                "--pick" => out.mode = Mode::Pick,
                "--add" => {
                    let name = value()?;
                    let style = crate::add::STYLES.iter().position(|s| s.0 == name);
                    let style = style.ok_or(format!("unknown style {name:?}"))?;
                    out.mode = Mode::Add { style, file: None };
                }
                "--file" => {
                    let path = value()?;
                    match &mut out.mode {
                        Mode::Add { file, .. } => *file = Some(path.into()),
                        _ => return Err("--file only goes with --add".into()),
                    }
                }
                "--guard" => {
                    let pid = value()?;
                    out.mode = Mode::Guard(pid.parse().map_err(|_| format!("bad pid {pid:?}"))?);
                }
                "--wallpaper" => out.wallpaper = Some(Wallpaper::parse(&value()?)),
                "--fps" => {
                    let fps = value()?;
                    out.fps = Some(parse_fps(&fps).ok_or(format!("unsupported frame rate {fps}"))?);
                }
                other => return Err(format!("unknown argument {other:?}")),
            }
        }
        Ok(out)
    }

    pub fn apply(&self, config: &mut Config) {
        if let Some(w) = &self.wallpaper {
            config.wallpaper = w.clone();
        }
        if let Some(fps) = self.fps {
            config.fps = fps;
        }
    }

    /// The same wishes, phrased for a daemon that is already running.
    pub fn as_commands(&self) -> Vec<String> {
        let set = self.wallpaper.as_ref().map(|w| format!("set {w}"));
        let fps = self.fps.map(|f| format!("fps {f}"));
        set.into_iter().chain(fps).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(args.iter().map(OsString::from))
    }

    #[test]
    fn parses_and_forwards() {
        let a = parse(&["--no-tray", "--wallpaper", "matrix", "--fps", "24"]).unwrap();
        assert!(!a.tray && a.guard);
        assert_eq!(a.as_commands(), ["set rain", "fps 24"]);
        let mut c = Config::default();
        a.apply(&mut c);
        assert_eq!((c.fps, c.wallpaper), (24, Wallpaper::Builtin("rain")));
        assert_eq!(parse(&["--guard", "12"]).unwrap().mode, Mode::Guard(12));
        let add = parse(&["--add", "braille", "--file", "a b.mp4"]).unwrap().mode;
        assert_eq!(add, Mode::Add { style: 1, file: Some("a b.mp4".into()) });
        assert!(crate::add::STYLES.iter().all(|s| parse(&["--add", s.0]).is_ok()));
    }

    #[test]
    fn rejects_nonsense() {
        assert!(parse(&["--fps", "31"]).is_err());
        assert!(parse(&["--fps"]).is_err());
        assert!(parse(&["--guard", "x"]).is_err());
        assert!(parse(&["starfield"]).is_err());
        assert!(parse(&["--add", "oil"]).is_err());
        assert!(parse(&["--file", "x.png"]).is_err());
    }
}
