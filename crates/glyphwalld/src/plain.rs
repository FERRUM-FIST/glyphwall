//! Pictures and videos shown as they are. The daemon holds no decoder, so each screen that shows
//! one gets a small program of its own, told when to play and when to rest.

use glyphwall_core::config::Tune;
use glyphwall_core::mouse::Mouse;
use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const NO_WINDOW: u32 = 0x0800_0000;
/// How long a player may take to remove its window before it is ended.
const GOODBYE: Duration = Duration::from_millis(500);

pub struct Player {
    /// Which monitor it covers.
    pub monitor: usize,
    child: Child,
    playing: bool,
    mouse: (Mouse, Option<u32>),
    fps: u32,
}

impl Player {
    pub fn id(&self) -> u32 {
        self.child.id()
    }
}

fn words((mouse, color): (Mouse, Option<u32>)) -> [String; 2] {
    [mouse.id().into(), color.map_or_else(|| "auto".into(), |c| format!("#{c:06x}"))]
}

impl Player {
    pub fn start(
        monitor: usize,
        screen: &str,
        file: &Path,
        mouse: (Mouse, Option<u32>),
        fps: u32,
        tune: Tune,
        spread: &str,
    ) -> io::Result<Self> {
        let exe = std::env::current_exe()?.with_file_name("glyphwall-player.exe");
        let child = Command::new(exe)
            .arg(file)
            .arg(screen)
            .args(words(mouse))
            .arg(fps.to_string())
            .args([tune.speed.to_string(), tune.flip.to_string(), tune.volume.to_string()])
            .arg(spread)
            .stdin(Stdio::piped())
            .creation_flags(NO_WINDOW)
            .spawn()?;
        Ok(Self { monitor, child, playing: true, mouse, fps })
    }

    pub fn play(&mut self, on: bool) {
        if self.playing != on {
            self.playing = on;
            if let Some(input) = &mut self.child.stdin {
                // A player that is gone is noticed by `ended`.
                let _ = input.write_all(if on { b"play\n" } else { b"pause\n" });
            }
        }
    }

    pub fn mouse(&mut self, mouse: (Mouse, Option<u32>)) {
        if self.mouse != mouse {
            self.mouse = mouse;
            if let Some(input) = &mut self.child.stdin {
                let [name, color] = words(mouse);
                let _ = writeln!(input, "mouse {name} {color}");
            }
        }
    }

    pub fn fps(&mut self, fps: u32) {
        if self.fps != fps {
            self.fps = fps;
            if let Some(input) = &mut self.child.stdin {
                let _ = writeln!(input, "fps {fps}");
            }
        }
    }

    /// How it ended, if it has.
    pub fn ended(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // Closing its input is the signal to leave.
        drop(self.child.stdin.take());
        let until = Instant::now() + GOODBYE;
        while self.ended().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        if self.ended().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
