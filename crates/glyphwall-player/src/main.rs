//! `glyphwall-player FILE SCREEN [MOUSE [COLOR [FPS [SPEED FLIP VOLUME [X,Y,W,H]]]]]`: shows one picture, video or editor scene behind
//! the desktop icons of one screen. The daemon writes `play`, `pause`, `mouse NAME COLOR` and `fps N`
//! to its input; when that input closes, because the daemon stopped or crashed, the player takes its window
//! away and ends.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    match play::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod play {
    use glyphwall_core::config::{parse_color, Tune};
    use glyphwall_core::mouse::Mouse;
    use glyphwall_player::{Live, Pointer, Span, Stage, VideoEvent};
    use glyphwall_win::desktop::Desktop;
    use glyphwall_win::events::{self, Event};
    use glyphwall_win::timer::Waiter;
    use glyphwall_win::monitors;
    use std::io::BufRead;
    use std::path::PathBuf;
    use std::sync::mpsc::{channel, TryRecvError};
    use std::time::{Duration, Instant, SystemTime};
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// Only wakes the loop; what happened is in the channel.
    const WAKE: u32 = WM_APP + 1;

    enum Told {
        Play(bool),
        Mouse(Mouse, Option<u32>),
        Fps(u32),
        Failed,
        End,
    }

    fn mouse(name: &str, color: &str) -> (Mouse, Option<u32>) {
        (Mouse::parse(name).unwrap_or(Mouse::All), parse_color(color).flatten())
    }

    pub fn run() -> Result<(), String> {
        let mut args = std::env::args_os().skip(1);
        let (Some(file), Some(screen)) = (args.next(), args.next()) else {
            return Err("usage: glyphwall-player FILE SCREEN [MOUSE [COLOR]]".into());
        };
        let (file, screen) = (PathBuf::from(file), screen.to_string_lossy().into_owned());
        let mut word = |otherwise: &str| {
            args.next().map_or(otherwise.to_string(), |a| a.to_string_lossy().into_owned())
        };
        let first = mouse(&word("all"), &word("auto"));
        let fps = word("60").parse().unwrap_or(60);
        let speed = word("100").parse().unwrap_or(100);
        let flip = word("false") == "true";
        let volume = word("0").parse().unwrap_or(0);
        let tune = Tune::new(speed, flip, volume).unwrap_or_default();
        // Where this screen lies on a stretched picture: x, y, width and height of all screens.
        let spread: Vec<u32> = word("").split(',').filter_map(|n| n.parse().ok()).collect();
        monitors::enable_dpi_awareness();
        // Not the efficiency mode the daemon uses: it makes timers late, which shows as stutter.
        let monitor = monitors::all()
            .into_iter()
            .find(|m| m.id == screen)
            .ok_or_else(|| format!("there is no screen {screen}"))?;
        let rect = monitor.rect;
        let room = (rect.width() as u32, rect.height() as u32);
        let span = match spread[..] {
            [x, y, w, h] if w > 0 && h > 0 => Span { at: (x, y), canvas: (w, h) },
            _ => Span::alone(room),
        };

        let mut message = MSG::default();
        // SAFETY: gives this thread its message queue before anyone posts to it.
        let thread = unsafe {
            let _ = PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE);
            GetCurrentThreadId()
        };
        let (tell, told) = channel();
        let post = move |what: Told, to: &std::sync::mpsc::Sender<Told>| {
            let _ = to.send(what);
            // SAFETY: posting to our own thread.
            let _ = unsafe { PostThreadMessageW(thread, WAKE, WPARAM(0), LPARAM(0)) };
        };
        let input = tell.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                let mut words = line.split_whitespace();
                match words.next() {
                    Some("play") => post(Told::Play(true), &input),
                    Some("pause") => post(Told::Play(false), &input),
                    Some("mouse") => {
                        let (m, c) = mouse(words.next().unwrap_or(""), words.next().unwrap_or(""));
                        post(Told::Mouse(m, c), &input);
                    }
                    Some("fps") => {
                        post(Told::Fps(words.next().and_then(|n| n.parse().ok()).unwrap_or(60)), &input)
                    }
                    _ => break,
                }
            }
            post(Told::End, &input);
        });

        let desktop = Desktop::attach(std::slice::from_ref(&monitor)).map_err(|e| e.to_string())?;
        let window = HWND(desktop.windows()[0].cast());
        let stage = Stage::new(Some(window), room).map_err(|e| e.to_string())?;
        let video = move |event| {
            if event == VideoEvent::Failed {
                post(Told::Failed, &tell);
            }
        };
        let mut live = Live::open(stage, &file, first.0, first.1, tune, span, video)?;
        live.set_fps(fps);

        let pointer = || {
            let mut at = POINT::default();
            // SAFETY: two plain reads of the input state.
            let (found, button) = unsafe { (GetCursorPos(&mut at), GetAsyncKeyState(VK_LBUTTON.0 as i32)) };
            let x = (at.x - rect.left) as f32 / room.0 as f32;
            let y = (at.y - rect.top) as f32 / room.1 as f32;
            (found.is_ok() && (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y))
                .then_some(Pointer { x, y, down: button < 0 })
        };
        let changed = || std::fs::metadata(&file).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        let mut saved = changed();
        let mut checked = Instant::now();
        let waiter = Waiter::default();
        let mut shown = false;
        let mut due = Instant::now();
        'run: loop {
            if live.step(live.reacts().then(pointer).flatten())? && !shown {
                desktop.show();
                shown = true;
            }
            // Until the first picture, keep asking; afterwards only while something can change. The
            // scene may be saved anew from the editor, even while nothing moves.
            let wait = if shown { live.pause_for() } else { Some(Duration::from_millis(15)) };
            // Counting from the last deadline, not from now, holds the frame rate steady.
            due = (due + wait.unwrap_or(Duration::from_secs(2))).max(Instant::now());
            if !waiter.wait(Some(due)) {
                break;
            }
            loop {
                match told.try_recv() {
                    Ok(Told::Play(on)) => live.play(on),
                    Ok(Told::Mouse(m, color)) => live.set_mouse(m, color),
                    Ok(Told::Fps(n)) => live.set_fps(n),
                    Ok(Told::Failed) => return Err(format!("Windows cannot play {}", file.display())),
                    Ok(Told::End) | Err(TryRecvError::Disconnected) => break 'run,
                    Err(TryRecvError::Empty) => break,
                }
            }
            if checked.elapsed() > Duration::from_secs(1) {
                checked = Instant::now();
                let now = changed();
                if now != saved {
                    saved = now;
                    live.reload();
                }
            }
            // The daemon starts a new player if Explorer takes the window.
            if std::iter::from_fn(events::next).any(|e| e == Event::WallpaperDestroyed) {
                return Err("the wallpaper window was closed".into());
            }
        }
        // Windows' video threads go first, then the window.
        drop(live);
        drop(desktop);
        Ok(())
    }
}
