//! Everything that waits for the wallpaper program or the disk happens on this thread, so the
//! window never stalls.

use glyphwall_core::config::{Config, Paths, Wallpaper};
use glyphwall_win::autostart::Autostart;
use glyphwall_win::{ipc, monitors, shell};
use std::collections::HashMap;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(5);
const REFRESH: Duration = Duration::from_secs(1);
const REFRESH_HIDDEN: Duration = Duration::from_secs(15);
const DETACHED_PROCESS: u32 = 0x8;

pub enum Order {
    /// On every screen, or on the one with this id.
    Set(Wallpaper, Option<String>),
    /// The same, but it goes back by itself unless kept.
    Try(Wallpaper, Option<String>),
    /// Keep what is being tried, or go back.
    EndTrial(bool),
    /// Changes one or more settings and makes the wallpaper follow.
    Change(Box<dyn FnOnce(&mut Config) + Send>),
    TogglePause,
    Next,
    /// Break the wallpaper apart and rebuild it, once.
    PlayEffect,
    Start,
    Stop,
    Autostart(bool),
    /// Moves a wallpaper from the library to the Recycle Bin.
    Remove(PathBuf),
    Refresh,
}

/// The outside world, replaceable in tests.
pub trait Daemon: Send {
    /// `None` if the wallpaper program is not running.
    fn request(&mut self, text: &str) -> io::Result<Option<String>>;
    fn start(&mut self) -> Result<(), String>;
    fn autostart(&self) -> bool;
    /// Id and size in pixels of every screen, from left to right.
    fn screens(&self) -> Vec<(String, (u32, u32))>;
    fn set_autostart(&mut self, on: bool) -> io::Result<()>;
}

pub struct Installed;

impl Installed {
    fn exe() -> io::Result<PathBuf> {
        Ok(std::env::current_exe()?.with_file_name("glyphwalld.exe"))
    }
}

impl Daemon for Installed {
    fn request(&mut self, text: &str) -> io::Result<Option<String>> {
        ipc::request(text, TIMEOUT)
    }

    fn start(&mut self) -> Result<(), String> {
        let exe = Self::exe().map_err(|e| e.to_string())?;
        let mut child = Command::new(&exe)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .map_err(|e| format!("{} could not be started: {e}", exe.display()))?;
        let deadline = Instant::now() + Duration::from_secs(10);
        while ipc::daemon_window().is_none() {
            if matches!(child.try_wait(), Ok(Some(_))) || Instant::now() > deadline {
                return Err("the wallpaper did not start; glyphwalld.log in the data folder says why".into());
            }
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn screens(&self) -> Vec<(String, (u32, u32))> {
        let size = |m: &monitors::Monitor| (m.rect.width() as u32, m.rect.height() as u32);
        monitors::all().into_iter().map(|m| (m.id.clone(), size(&m))).collect()
    }

    fn autostart(&self) -> bool {
        Self::exe().is_ok_and(|exe| Autostart::default().is_enabled(&exe))
    }

    fn set_autostart(&mut self, on: bool) -> io::Result<()> {
        match on {
            true => Autostart::default().enable(&Self::exe()?, &[]),
            false => Autostart::default().disable(),
        }
    }
}

/// What the window shows about the world, refreshed once a second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub running: bool,
    /// The lines of `glyphwall status`.
    pub status: HashMap<String, String>,
    pub config: Config,
    pub files: Vec<PathBuf>,
    pub autostart: bool,
    pub screens: Vec<(String, (u32, u32))>,
}

impl Snapshot {
    pub fn get(&self, key: &str) -> &str {
        self.status.get(key).map_or("", String::as_str)
    }

    pub fn user_paused(&self) -> bool {
        self.get("state") == "Paused-User"
    }

    /// What is on the screens right now, from left to right, each wallpaper once.
    pub fn shown(&self) -> Vec<&Wallpaper> {
        if self.screens.is_empty() {
            return vec![&self.config.wallpaper];
        }
        let mut shown = Vec::new();
        for (id, _) in &self.screens {
            let wallpaper = self.config.wallpaper_on(id);
            if !shown.contains(&wallpaper) {
                shown.push(wallpaper);
            }
        }
        shown
    }

    /// Whether this screen, or with `None` every one, shows the wallpaper right now.
    pub fn shows(&self, wallpaper: &Wallpaper, screen: Option<&str>) -> bool {
        self.running
            && match screen {
                Some(id) => self.config.wallpaper_on(id) == wallpaper,
                None => self.shown() == [wallpaper],
            }
    }

    /// Whether any screen shows the wallpaper right now.
    pub fn uses(&self, wallpaper: &Wallpaper) -> bool {
        self.running && self.shown().contains(&wallpaper)
    }
}

pub struct Link {
    orders: Sender<Order>,
    snapshot: Arc<Mutex<Snapshot>>,
    /// Results worth telling the user.
    pub notes: Receiver<Result<String, String>>,
    visible: Arc<AtomicBool>,
}

impl Link {
    pub fn start(paths: Paths, daemon: Box<dyn Daemon>, repaint: impl Fn() + Send + 'static) -> Self {
        let (orders, ordered) = channel();
        let (tell, notes) = channel();
        let snapshot = Arc::new(Mutex::new(Snapshot {
            config: Config::load(&paths.config()).0,
            ..Default::default()
        }));
        let visible = Arc::new(AtomicBool::new(true));
        let (shared, seen) = (snapshot.clone(), visible.clone());
        thread::spawn(move || {
            let mut worker = Worker { paths, daemon };
            loop {
                let fresh = worker.look();
                let mut current = shared.lock().unwrap_or_else(PoisonError::into_inner);
                let changed = *current != fresh;
                *current = fresh;
                drop(current);
                if changed {
                    repaint();
                }
                let pause = if seen.load(Ordering::Relaxed) { REFRESH } else { REFRESH_HIDDEN };
                match ordered.recv_timeout(pause) {
                    Ok(order) => {
                        if let Some(note) = worker.obey(order).transpose() {
                            let _ = tell.send(note);
                            repaint();
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Self { orders, snapshot, notes, visible }
    }

    pub fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }

    pub fn change(&self, change: impl FnOnce(&mut Config) + Clone + Send + 'static) {
        // Shown at once; the thread confirms or corrects it a moment later.
        change.clone()(&mut self.snapshot.lock().unwrap_or_else(PoisonError::into_inner).config);
        self.order(Order::Change(Box::new(change)));
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn set_visible(&self, visible: bool) {
        if self.visible.swap(visible, Ordering::Relaxed) != visible && visible {
            self.order(Order::Refresh);
        }
    }
}

struct Worker {
    paths: Paths,
    daemon: Box<dyn Daemon>,
}

impl Worker {
    fn look(&mut self) -> Snapshot {
        let answer = self.daemon.request("status").ok().flatten();
        let lines = answer.as_deref().unwrap_or_default().lines();
        Snapshot {
            running: answer.is_some(),
            status: lines
                .filter_map(|l| l.split_once(": "))
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
            config: Config::load(&self.paths.config()).0,
            files: self.paths.wallpapers(),
            autostart: self.daemon.autostart(),
            screens: self.daemon.screens(),
        }
    }

    /// Sends a command; false if nobody is there to receive it.
    fn command(&mut self, text: &str) -> Result<bool, String> {
        match self.daemon.request(text) {
            Ok(Some(answer)) => match answer.strip_prefix("error: ") {
                Some(e) if e.starts_with("config.ini") || e.contains("unsupported .gwall version") => {
                    Err("The wallpaper on your desktop is an older version. Turn it off and start it again.".into())
                }
                Some(e) => Err(e.to_owned()),
                None => Ok(true),
            },
            Ok(None) => Ok(false),
            Err(e) => Err(format!("The wallpaper does not answer: {e}")),
        }
    }

    fn save(&mut self, change: impl FnOnce(&mut Config)) -> Result<(), String> {
        // The tray may have changed something since the last look.
        let path = self.paths.config();
        let mut config = Config::load(&path).0;
        change(&mut config);
        config.save(&path).map_err(|e| format!("The settings could not be saved: {e}"))
    }

    fn obey(&mut self, order: Order) -> Result<Option<String>, String> {
        match order {
            Order::Set(wallpaper, screen) => {
                let name = wallpaper.name();
                let text = match &screen {
                    Some(id) => format!("set_on {id} {wallpaper}"),
                    None => format!("set {wallpaper}"),
                };
                if !self.command(&text)? {
                    self.save(|c| c.put(wallpaper, screen.as_deref()))?;
                    self.daemon.start()?;
                }
                Ok(Some(format!("{name} is on your desktop.")))
            }
            Order::Try(wallpaper, screen) => {
                let text = match &screen {
                    Some(id) => format!("try_on {id} {wallpaper}"),
                    None => format!("try {wallpaper}"),
                };
                if !self.command(&text)? {
                    self.daemon.start()?;
                    self.command(&text)?;
                }
                Ok(Some(format!("{} stays for a minute unless you keep it.", wallpaper.name())))
            }
            Order::EndTrial(keep) => self.command(if keep { "keep" } else { "revert" }).map(|_| None),
            Order::Change(change) => {
                self.save(change)?;
                self.command("reload").map(|_| None)
            }
            Order::TogglePause => self.command("toggle").map(|_| None),
            Order::Next => self.command("next").map(|_| None),
            Order::PlayEffect => self.command("effect").map(|_| None),
            Order::Start => self.daemon.start().map(|()| None),
            Order::Stop => {
                self.command("stop")?;
                let deadline = Instant::now() + TIMEOUT;
                while matches!(self.daemon.request("status"), Ok(Some(_))) && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(50));
                }
                Ok(None)
            }
            Order::Autostart(on) => {
                let result = self.daemon.set_autostart(on);
                result.map(|()| None).map_err(|e| format!("Start with Windows could not be changed: {e}"))
            }
            Order::Remove(path) => {
                let name = Wallpaper::File(path.clone()).name();
                shell::recycle(&path).map_err(|e| format!("{name}: {e}"))?;
                Ok(Some(format!("{name} is in the Recycle Bin.")))
            }
            Order::Refresh => Ok(None),
        }
    }
}
