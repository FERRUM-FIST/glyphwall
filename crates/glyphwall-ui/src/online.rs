//! Wallpapers from MoeWalls and DesktopHut. Neither offers programs a way in, so their pages open in
//! the browser and whatever is downloaded there shows up here, ready to install. Nothing is scraped
//! and GlyphWall itself downloads nothing.

use crate::app::App;
use crate::bundle;
use crate::theme::{self, Key};
use eframe::egui::*;
use glyphwall_core::config::Plain;
use glyphwall_win::shell;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const SITES: [(&str, &str); 2] =
    [("Open MoeWalls", "https://moewalls.com/"), ("Open DesktopHut", "https://www.desktophut.com/")];
const SHOWN: usize = 20;
const LOOK_AGAIN: Duration = Duration::from_secs(2);

pub struct GetMore {
    found: Vec<PathBuf>,
    /// A search of the folder under way; big or cloud-only files can make it slow.
    looking: Option<Receiver<Vec<PathBuf>>>,
    looked: Instant,
}

impl GetMore {
    pub fn open() -> Self {
        let mut list = Self { found: Vec::new(), looking: None, looked: Instant::now() };
        list.look();
        list
    }

    fn look(&mut self) {
        let (tell, told) = channel();
        thread::spawn(move || {
            let found = shell::downloads_folder().map(|f| downloads(&f)).unwrap_or_default();
            let _ = tell.send(found);
        });
        self.looking = Some(told);
    }
}

/// The videos and wallpaper zips in `folder`, newest first. Unfinished downloads carry another
/// extension in every browser and so are left out.
pub fn downloads(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .filter(|(_, p)| Plain::of(p) == Some(Plain::Video) || bundle::is_bundle(p))
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    let wallpaper = |p: &PathBuf| !bundle::is_bundle(p) || bundle::holds_wallpaper(p);
    found.into_iter().map(|f| f.1).filter(wallpaper).take(SHOWN).collect()
}

impl App {
    pub fn get_more_dialog(&mut self, ctx: &Context) {
        let Some(mut list) = self.get_more.take() else { return };
        if let Some(found) = list.looking.as_ref().and_then(|l| l.try_recv().ok()) {
            list.found = found;
            list.looking = None;
            list.looked = Instant::now();
        } else if list.looking.is_none() && list.looked.elapsed() >= LOOK_AGAIN {
            list.look();
        }
        let mut install = None;
        let mut close = false;
        let modal = Modal::new(Id::unique("get more")).frame(theme::dialog()).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.label(RichText::new("Get more wallpapers").size(18.0));
            ui.label("Download a video or zip from either site; it appears here by itself.");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (label, address) in SITES {
                    if theme::key(ui, label, Key::Plain).clicked() {
                        if let Err(e) = shell::open_url(address) {
                            self.say(Err(format!("The page could not be opened. {e}")));
                        }
                    }
                }
            });
            ui.add_space(10.0);
            ui.label(RichText::new("In your Downloads folder").color(theme::MUTED));
            ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                if list.found.is_empty() {
                    ui.label(if list.looking.is_some() { "Looking…" } else { "No videos or wallpaper zips yet." });
                }
                for path in &list.found {
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::key(ui, "Install", Key::Plain).clicked() {
                                install = Some(path.clone());
                            }
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(Label::new(bundle::title(path)).truncate());
                            });
                        });
                    });
                }
            });
            ui.add_space(8.0);
            close = theme::key(ui, "Done", Key::Plain).clicked();
        });
        ctx.request_repaint_after(if list.looking.is_some() { Duration::from_millis(100) } else { LOOK_AGAIN });
        if let Some(path) = install {
            if bundle::is_bundle(&path) {
                self.add_bundle(path);
            } else {
                let name = bundle::title(&path);
                self.use_as_is(path, name);
            }
        } else if !close && !modal.should_close() {
            self.get_more = Some(list);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_videos_and_wallpaper_zips_are_offered() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.mp4", "half.mp4.crdownload", "notes.pdf", "broken.zip", "photo.jpg"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        let mut zip = zip::ZipWriter::new(std::fs::File::create(dir.path().join("web.zip")).unwrap());
        zip.start_file("data.js", zip::write::SimpleFileOptions::default()).unwrap();
        zip.finish().unwrap();
        let mut names: Vec<_> =
            downloads(dir.path()).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["a.mp4", "web.zip"]);
    }
}
