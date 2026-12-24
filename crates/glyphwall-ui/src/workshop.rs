//! Wallpapers from Wallpaper Engine. Steam downloads what its owner subscribes to in the
//! Workshop; this finds those downloads and puts them in the library.
//!
//! Wallpapers downloaded some other way are added by their folder, which is remembered.
//!
//! Videos play as they are. "Scenes" are drawn by Wallpaper Engine's own renderer, so only their
//! preview picture can be used. Web pages and applications are never run.

use crate::app::{App, Card};
use crate::theme::{self, Icon, Key};
use eframe::egui::*;
use glyphwall_core::config::{Plain, Wallpaper};
use glyphwall_win::{shell, tray};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::thread;

/// Wallpaper Engine's number on Steam.
const APP: &str = "431960";
const FILTER: &str = "Wallpaper Engine wallpaper\0project.json;*.zip;*.mp4;*.webm;*.mov;*.gif;*.png;*.jpg\0\0";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    /// The wallpaper itself: a video or a picture.
    Whole(PathBuf),
    /// Only its preview picture.
    Preview(PathBuf),
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    pub offer: Offer,
    /// A picture to show in the list.
    pub preview: Option<PathBuf>,
}

pub struct Workshop {
    pub items: Vec<Item>,
    pub steam: bool,
    /// Folders the user added.
    pub folders: Vec<PathBuf>,
    picking: Option<Receiver<Option<PathBuf>>>,
}

impl Workshop {
    /// `memory` is the file that lists the added folders.
    pub fn look(memory: &Path) -> Self {
        let steam = shell::steam_folder().filter(|f| f.is_dir());
        let folders = remembered(memory);
        let mut items = steam.as_deref().map(|s| scan(&libraries(s))).unwrap_or_default();
        items.extend(folders.iter().flat_map(|f| collect(f)));
        sort(&mut items);
        items.dedup();
        Self { items, steam: steam.is_some(), folders, picking: None }
    }
}

pub fn remembered(memory: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(memory).unwrap_or_default();
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).collect()
}

pub fn remember(memory: &Path, folder: &Path) -> std::io::Result<()> {
    let mut folders = remembered(memory);
    if !folders.iter().any(|f| f == folder) {
        folders.push(folder.to_path_buf());
    }
    if let Some(parent) = memory.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let lines: String = folders.iter().map(|f| format!("{}\n", f.display())).collect();
    std::fs::write(memory, lines)
}

/// What a folder holds: one wallpaper, a collection of them, or loose videos and pictures.
pub fn collect(folder: &Path) -> Vec<Item> {
    // A collection can be nested, as in `download/431960/<number>`; no need to look further.
    fn walk(folder: &Path, depth: u32, items: &mut Vec<Item>) {
        if let Some(item) = read(folder) {
            items.push(item);
            return;
        }
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if depth > 0 {
                    walk(&path, depth - 1, items);
                }
            } else if Plain::of(&path).is_some() {
                let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let preview = (Plain::of(&path) == Some(Plain::Picture)).then(|| path.clone());
                items.push(Item { title, offer: Offer::Whole(path), preview });
            }
        }
    }
    let mut items = Vec::new();
    walk(folder, 3, &mut items);
    items
}

/// What can be had whole first, then previews, then what cannot be shown.
fn sort(items: &mut [Item]) {
    let rank = |offer: &Offer| match offer {
        Offer::Whole(_) => 0,
        Offer::Preview(_) => 1,
        Offer::Nothing => 2,
    };
    items.sort_by(|a, b| {
        let key = |i: &Item| (rank(&i.offer), i.title.to_lowercase());
        key(a).cmp(&key(b))
    });
}

/// Steam and every other folder it installs games to.
pub fn libraries(steam: &Path) -> Vec<PathBuf> {
    let mut all = vec![steam.to_path_buf()];
    let listed = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
    for line in listed.lines() {
        // Lines look like:  "path"    "D:\\SteamLibrary"
        let mut parts = line.split('"').skip(1).step_by(2);
        if let (Some("path"), Some(value)) = (parts.next(), parts.next()) {
            let folder = PathBuf::from(value.replace("\\\\", "\\"));
            let known = |f: &PathBuf| f.to_string_lossy().eq_ignore_ascii_case(&folder.to_string_lossy());
            if !all.iter().any(known) {
                all.push(folder);
            }
        }
    }
    all
}

/// Every wallpaper in these Steam folders, by title.
pub fn scan(libraries: &[PathBuf]) -> Vec<Item> {
    let mut items = Vec::new();
    for library in libraries {
        let apps = library.join("steamapps");
        let own = apps.join("common").join("wallpaper_engine").join("projects");
        let places = [apps.join("workshop").join("content").join(APP), own.join("myprojects"), own.join("defaultprojects")];
        for place in places {
            let folders = std::fs::read_dir(place).into_iter().flatten().flatten();
            items.extend(folders.filter_map(|f| read(&f.path())));
        }
    }
    sort(&mut items);
    items
}

/// The wallpaper described by `folder/project.json`.
pub fn read(folder: &Path) -> Option<Item> {
    let text = std::fs::read_to_string(folder.join("project.json")).ok()?;
    let project: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let text = |key: &str| project.get(key).and_then(Value::as_str);
    // Only files inside the wallpaper's own folder, whatever the description says.
    let inside = |name: &str| {
        let plain = Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        Some(folder.join(name)).filter(|p| plain && p.is_file())
    };
    let preview = text("preview").and_then(inside).filter(|p| Plain::of(p) == Some(Plain::Picture));
    let kind = text("type").unwrap_or_default().to_ascii_lowercase();
    let offer = match kind.as_str() {
        "video" => text("file").and_then(inside).filter(|p| Plain::of(p).is_some()).map(Offer::Whole),
        "scene" => preview.clone().map(Offer::Preview),
        _ => None,
    };
    let title = text("title").map(str::trim).filter(|t| !t.is_empty());
    let title = title.map(String::from).or_else(|| Some(folder.file_name()?.to_string_lossy().into_owned()))?;
    Some(Item { title, offer: offer.unwrap_or(Offer::Nothing), preview })
}

impl App {
    fn folder_memory(&self) -> PathBuf {
        self.paths.root.join("wallpaper-folders.txt")
    }

    pub fn show_workshop(&mut self) {
        self.workshop = Some(Workshop::look(&self.folder_memory()));
    }

    /// Lists what a folder holds, now and next time.
    pub fn add_folder(&mut self, folder: &Path) {
        if collect(folder).is_empty() {
            self.say(Err(format!("No wallpapers, videos or pictures were found in {}.", folder.display())));
        } else if let Err(e) = remember(&self.folder_memory(), folder) {
            self.say(Err(format!("The folder could not be remembered. {e}")));
        }
        self.show_workshop();
    }

    pub fn workshop_dialog(&mut self, ctx: &Context) {
        let Some(mut workshop) = self.workshop.take() else { return };
        if let Some(picked) = workshop.picking.as_ref().and_then(|p| p.try_recv().ok()) {
            workshop.picking = None;
            if let Some(path) = picked {
                if path.is_dir() {
                    self.add_folder(&path);
                    return;
                }
                if self.install_picked(&path) {
                    return;
                }
            }
        }
        let mut install = None;
        let mut again = false;
        let mut forget = false;
        let modal = Modal::new(Id::unique("workshop")).frame(theme::dialog()).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.label(RichText::new("Wallpaper Engine").heading());
            crate::settings::note(
                ui,
                "What Steam has downloaded is listed here. Add the folder of wallpapers you keep elsewhere, or drop it onto the window.",
            );
            ui.add_space(8.0);
            if workshop.items.is_empty() {
                ui.label(match workshop.steam {
                    true => "No Wallpaper Engine wallpapers are on this PC yet.",
                    false => "Nothing here yet. Steam was not found on this PC.",
                });
                crate::settings::note(ui, "The Workshop needs Wallpaper Engine in your Steam library.");
            } else {
                let height = (ctx.content_rect().height() - 260.0).clamp(120.0, 420.0);
                ScrollArea::vertical().max_height(height).show(ui, |ui| {
                    for item in &workshop.items {
                        self.workshop_row(ui, item, &mut install);
                    }
                });
            }
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                if theme::icon_key(ui, Icon::Plus, "Get more in the Workshop").clicked() {
                    if let Err(e) = shell::open_url(&format!("steam://url/SteamWorkshopPage/{APP}")) {
                        self.say(Err(e.to_string()));
                    }
                }
                again = theme::key(ui, "Look again", Key::Plain).clicked();
                let folder = theme::key(ui, "Add a folder", Key::Plain).clicked();
                let file = theme::key(ui, "Open a file", Key::Plain).clicked();
                if (folder || file) && workshop.picking.is_none() {
                    let (tell, picked) = channel();
                    workshop.picking = Some(picked);
                    let ctx = self.ctx.clone();
                    thread::spawn(move || {
                        let chosen = match folder {
                            true => shell::pick_folder("Choose the folder with your wallpapers"),
                            false => tray::pick_file("Choose a project.json, video or picture", FILTER, None),
                        };
                        let _ = tell.send(chosen);
                        ctx.request_repaint();
                    });
                }
                if !workshop.folders.is_empty() {
                    forget = theme::key(ui, "Forget added folders", Key::Plain).clicked();
                }
                theme::key(ui, "Close", Key::Plain).clicked()
            })
            .inner
        });
        if let Some((file, name)) = install {
            self.use_as_is(file, name);
            return;
        }
        if forget {
            // Only the list; the folders themselves are not touched.
            let _ = std::fs::remove_file(self.folder_memory());
        }
        if again || forget {
            workshop = Workshop::look(&self.folder_memory());
        }
        if !(modal.inner || modal.should_close()) {
            self.workshop = Some(workshop);
        }
    }

    fn workshop_row(&mut self, ui: &mut Ui, item: &Item, install: &mut Option<(PathBuf, String)>) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(96.0, 54.0), Sense::hover());
            ui.painter().rect_filled(rect, 8.0, theme::SCREEN);
            if let Some(preview) = item.preview.as_ref().filter(|_| ui.is_rect_visible(rect)) {
                let key = Wallpaper::File(preview.clone());
                match self.cards.get(&key) {
                    Some(Card::Ready(texture)) => theme::cover(ui, rect, texture, 8.0),
                    Some(_) => {}
                    None => {
                        self.engine.card(key.clone(), true, None);
                        self.cards.insert(key, Card::Asked);
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (label, file, name) = match &item.offer {
                    Offer::Whole(file) => ("Install", Some(file), item.title.clone()),
                    Offer::Preview(file) => ("Install preview", Some(file), format!("{} (preview)", item.title)),
                    Offer::Nothing => ("Not supported", None, String::new()),
                };
                let button = ui.add_enabled(file.is_some(), Button::new(label).min_size(vec2(120.0, 36.0)));
                button.widget_info(|| {
                    WidgetInfo::labeled(Role::Button, file.is_some(), format!("{label}: {}", item.title))
                });
                if let Some(file) = file.filter(|_| button.clicked()) {
                    *install = Some((file.clone(), name));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(&item.title).truncate());
                });
            });
        });
    }

    /// Installs a hand-picked file; false leaves the list open.
    fn install_picked(&mut self, path: &Path) -> bool {
        if crate::bundle::is_bundle(path) {
            self.add_bundle(path.to_path_buf());
        } else if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("project.json")) {
            match path.parent().and_then(read) {
                Some(Item { offer: Offer::Whole(file), title, .. }) => self.use_as_is(file, title),
                Some(Item { offer: Offer::Preview(file), title, .. }) => self.use_as_is(file, format!("{title} (preview)")),
                _ => {
                    self.say(Err("That kind of Wallpaper Engine wallpaper cannot be shown.".into()));
                    return false;
                }
            }
        } else {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            self.use_as_is(path.to_path_buf(), name);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_added_folder_offers_wallpapers_and_loose_files_and_is_remembered() {
        let root = std::env::temp_dir().join(format!("glyphwall-folder-{}", std::process::id()));
        let numbered = root.join("kept").join("431960").join("77");
        std::fs::create_dir_all(&numbered).unwrap();
        std::fs::write(numbered.join("project.json"), r#"{"title":"Waves","type":"video","file":"a.mp4"}"#).unwrap();
        std::fs::write(numbered.join("a.mp4"), b"x").unwrap();
        std::fs::write(root.join("kept").join("Hills.png"), b"x").unwrap();
        std::fs::write(root.join("kept").join("notes.txt"), b"x").unwrap();
        let titles: Vec<String> = collect(&root.join("kept")).iter().map(|i| i.title.clone()).collect();
        assert_eq!(titles.len(), 2);
        assert!(titles.contains(&"Waves".into()) && titles.contains(&"Hills".into()));
        // A single wallpaper's folder gives just that one.
        assert_eq!(collect(&numbered).len(), 1);

        let memory = root.join("data").join("wallpaper-folders.txt");
        remember(&memory, &numbered).unwrap();
        remember(&memory, &numbered).unwrap();
        assert_eq!(remembered(&memory), [numbered]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn downloads_are_found_and_sorted_by_what_can_be_done_with_them() {
        let root = std::env::temp_dir().join(format!("glyphwall-workshop-{}", std::process::id()));
        let content = root.join("other").join("steamapps").join("workshop").join("content").join(APP);
        let add = |id: &str, json: &str, files: &[&str]| {
            let folder = content.join(id);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("project.json"), json).unwrap();
            for f in files {
                std::fs::write(folder.join(f), b"x").unwrap();
            }
        };
        add("1", r#"{"title":"Waves","type":"Video","file":"a.mp4","preview":"p.jpg"}"#, &["a.mp4", "p.jpg"]);
        add("2", r#"{"title":"City","type":"scene","file":"scene.json","preview":"preview.gif"}"#, &["preview.gif"]);
        add("3", r#"{"title":"Clock","type":"web","file":"index.html"}"#, &["index.html"]);
        add("4", r#"{"title":"Sly","type":"video","file":"..\\1\\a.mp4"}"#, &[]);
        add("5", "not json", &[]);
        let steam = root.join("steam");
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        let other = root.join("other").display().to_string().replace('\\', "\\\\");
        let list = format!("\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{other}\"\n\t}}\n}}\n");
        std::fs::write(steam.join("steamapps").join("libraryfolders.vdf"), list).unwrap();

        let items = scan(&libraries(&steam));
        let titles: Vec<&str> = items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Waves", "City", "Clock", "Sly"]);
        assert_eq!(items[0].offer, Offer::Whole(content.join("1").join("a.mp4")));
        assert_eq!(items[1].offer, Offer::Preview(content.join("2").join("preview.gif")));
        assert_eq!((&items[2].offer, &items[3].offer), (&Offer::Nothing, &Offer::Nothing));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
