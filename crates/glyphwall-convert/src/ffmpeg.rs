//! Optional FFmpeg front end: a child process that pipes raw frames. Nothing is ever linked.

use crate::cells::{Fit, Layout, Picture};
use crate::{Error, Options, Result, Sink};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, thread};

/// `GLYPHWALL_FFMPEG`, or `ffmpeg.exe` from an absolute PATH entry.
pub fn find() -> Option<PathBuf> {
    if let Some(path) = env::var_os("GLYPHWALL_FFMPEG").map(PathBuf::from) {
        return path.is_file().then_some(path);
    }
    let name = format!("ffmpeg{}", env::consts::EXE_SUFFIX);
    // Relative entries would let a stray file in the current directory run as ffmpeg.
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&name))
        .find(|p| p.is_file())
}

pub fn decode(exe: &Path, input: &Path, options: &Options, sink: &mut Sink) -> Result<()> {
    // Let FFmpeg do the bulk of the downscaling; about four pixels per cell edge are plenty.
    let (gw, gh) = options.grid_px()?;
    let shrink = (options.cell.0.min(options.cell.1) as u32 / 4).max(1);
    let (w, h) = ((gw / shrink).max(2), (gh / shrink).max(2));
    let scale = match options.fit {
        Fit::Stretch => format!("scale={w}:{h}:flags=area"),
        Fit::Cover => {
            format!("scale={w}:{h}:flags=area:force_original_aspect_ratio=increase,crop={w}:{h}")
        }
        Fit::Contain => format!(
            "scale={w}:{h}:flags=area:force_original_aspect_ratio=decrease,\
             pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=0x{:06x}",
            options.background
        ),
    };
    let mut command = Command::new(exe);
    command.args(["-v", "error", "-nostdin", "-protocol_whitelist", "file,pipe"]);
    if options.start_secs > 0.0 {
        command.args(["-ss", &options.start_secs.to_string()]);
    }
    if let Some(secs) = options.max_secs {
        command.args(["-t", &secs.to_string()]);
    }
    // An absolute path can be mistaken for neither an option nor a URL.
    command.arg("-i").arg(std::path::absolute(input)?);
    command.args(["-map", "0:v:0", "-vf", &format!("fps={},{scale},setsar=1", options.fps)]);
    command.args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error::Video(format!("could not start {}: {e}", exe.display())))?;

    let mut stdout = child.stdout.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");
    // Drained on a thread so a chatty FFmpeg cannot fill the pipe and deadlock.
    let messages = thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text);
        String::from_utf8_lossy(&text).trim().to_owned()
    });

    let stride = w as usize * 3;
    let mut frame = vec![0u8; stride * h as usize];
    let offset = (options.start_secs * 1e6) as u64;
    let at = |i: u64| offset + i * 1_000_000 / options.fps as u64;
    let mut outcome = Ok(());
    let mut wanted = true;
    for i in 0.. {
        match stdout.read_exact(&mut frame) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(e) => {
                outcome = Err(e.into());
                break;
            }
        }
        let picture = Picture {
            width: w as usize,
            height: h as usize,
            stride,
            bottom_up: false,
            layout: Layout::Rgb,
            data: &frame,
        };
        match sink(&picture, at(i), at(i + 1)) {
            Ok(true) => {}
            Ok(false) => {
                wanted = false;
                break;
            }
            Err(e) => {
                outcome = Err(e);
                break;
            }
        }
    }
    drop(stdout);
    if outcome.is_err() || !wanted {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let messages = messages.join().unwrap_or_default();
    outcome?;
    if wanted && !status.success() {
        return Err(Error::Video(format!("ffmpeg failed ({status}): {messages}")));
    }
    Ok(())
}
