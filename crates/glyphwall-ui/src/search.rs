//! Pictures from Wallhaven and NASA, which both offer programs a public way in. Only what was
//! searched for is sent, and only when the user asks. Windows' own `curl` does the fetching.

use crate::app::App;
use crate::theme::{self, Key};
use eframe::egui::*;
use serde_json::Value;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;
use std::time::Duration;

const NO_WINDOW: u32 = 0x0800_0000;
const SHOWN: usize = 12;
/// Nothing larger than this is fetched.
const LARGEST: &str = "40000000";
/// Addresses come from the services' answers; only these are followed.
const HOSTS: [&str; 5] =
    ["wallhaven.cc", "w.wallhaven.cc", "th.wallhaven.cc", "images-api.nasa.gov", "images-assets.nasa.gov"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    Wallhaven,
    Nasa,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub title: String,
    pub thumb: String,
    /// The full picture; the later ones are tried if the first is not there.
    pub full: Vec<String>,
}

enum News {
    Found(Hit, Option<ColorImage>),
    Searched(Result<(), String>),
    Got(Result<(PathBuf, String), String>),
}

pub struct Search {
    words: String,
    site: Site,
    hits: Vec<(Hit, Option<TextureHandle>)>,
    pictures: Vec<(usize, ColorImage)>,
    news: Option<Receiver<News>>,
    /// A picture is being fetched.
    getting: bool,
    said: String,
}

impl Search {
    pub fn open() -> Self {
        Self {
            words: String::new(),
            site: Site::Wallhaven,
            hits: Vec::new(),
            pictures: Vec::new(),
            news: None,
            getting: false,
            said: String::new(),
        }
    }
}

/// Everything but letters, digits and a few marks as `%XX`, so that the words stay words.
fn encode(words: &str) -> String {
    words
        .trim()
        .bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn address(site: Site, words: &str) -> String {
    let words = encode(words);
    match site {
        // Purity 100 is "safe for work" only.
        Site::Wallhaven => {
            format!("https://wallhaven.cc/api/v1/search?q={words}&purity=100&atleast=1920x1080&ratios=16x9")
        }
        Site::Nasa => format!("https://images-api.nasa.gov/search?q={words}&media_type=image"),
    }
}

/// An `https` address on one of the two services.
fn trusted(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(host, _)| HOSTS.contains(&host))
}

/// The pictures named in a service's answer.
pub fn hits(site: Site, answer: &str) -> Result<Vec<Hit>, String> {
    let answer: Value = serde_json::from_str(answer).map_err(|_| "The answer could not be read.")?;
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let list = match site {
        Site::Wallhaven => &answer["data"],
        Site::Nasa => &answer["collection"]["items"],
    };
    let list = list.as_array().ok_or("The answer could not be read.")?;
    let hit = |item: &Value| match site {
        Site::Wallhaven => Hit {
            title: format!("Wallhaven {}", text(&item["id"])),
            thumb: text(&item["thumbs"]["small"]),
            full: vec![text(&item["path"])],
        },
        Site::Nasa => {
            let thumb = text(&item["links"][0]["href"]).replace(' ', "%20");
            let full = ["~large", "~orig"].map(|size| thumb.replace("~thumb", size)).to_vec();
            Hit { title: text(&item["data"][0]["title"]), thumb, full }
        }
    };
    let good = |h: &Hit| trusted(&h.thumb) && h.full.iter().all(|u| trusted(u));
    Ok(list.iter().map(hit).filter(good).take(SHOWN).collect())
}

fn fetch(url: &str, into: Option<&Path>) -> Result<Vec<u8>, String> {
    if !trusted(url) {
        return Err("That address is not one of the two services.".into());
    }
    let system = std::env::var_os("SystemRoot").map_or_else(|| "C:\\Windows".into(), PathBuf::from);
    let mut curl = Command::new(system.join("System32").join("curl.exe"));
    curl.args(["--silent", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https"])
        .args(["--max-time", "60", "--max-filesize", LARGEST])
        .creation_flags(NO_WINDOW);
    if let Some(file) = into {
        curl.arg("--output").arg(file);
    }
    let done = curl.arg(url).output().map_err(|e| format!("curl could not be started: {e}"))?;
    match done.status.success() {
        true => Ok(done.stdout),
        false => Err("No answer. Check the connection and try again.".into()),
    }
}

fn small(bytes: &[u8]) -> Option<ColorImage> {
    let picture = image::load_from_memory(bytes).ok()?.thumbnail(320, 180).into_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, &picture))
}

fn search(site: Site, words: String, tell: Sender<News>, repaint: Context) {
    let say = |news| {
        let sent = tell.send(news).is_ok();
        repaint.request_repaint();
        sent
    };
    let found = fetch(&address(site, &words), None)
        .and_then(|bytes| hits(site, &String::from_utf8_lossy(&bytes)));
    match found {
        Ok(found) => {
            for hit in found {
                let picture = fetch(&hit.thumb, None).ok().and_then(|b| small(&b));
                // The window was closed or a new search begun.
                if !say(News::Found(hit, picture)) {
                    return;
                }
            }
            say(News::Searched(Ok(())));
        }
        Err(e) => {
            say(News::Searched(Err(e)));
        }
    }
}

/// Fetches the full picture into the temporary folder.
fn get(hit: &Hit) -> Result<(PathBuf, String), String> {
    let folder = std::env::temp_dir().join("GlyphWall-search");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let mut last = String::from("There is no picture to fetch.");
    for url in &hit.full {
        let extension = if url.ends_with(".png") { "png" } else { "jpg" };
        let file = folder.join(format!("picture.{extension}"));
        match fetch(url, Some(&file)) {
            Ok(_) => return Ok((file, hit.title.chars().take(60).collect())),
            Err(e) => last = e,
        }
    }
    Err(last)
}

impl App {
    pub fn search_dialog(&mut self, ctx: &Context) {
        let Some(mut state) = self.search.take() else { return };
        let mut arrived = None;
        for news in state.news.iter().flat_map(Receiver::try_iter) {
            match news {
                News::Found(hit, picture) => {
                    if let Some(picture) = picture {
                        state.pictures.push((state.hits.len(), picture));
                    }
                    state.hits.push((hit, None));
                }
                News::Searched(result) => {
                    state.said = match result {
                        Ok(()) if state.hits.is_empty() => "Nothing found.".into(),
                        Ok(()) => String::new(),
                        Err(e) => e,
                    };
                }
                News::Got(result) => {
                    state.getting = false;
                    match result {
                        Ok(got) => arrived = Some(got),
                        Err(e) => state.said = e,
                    }
                }
            }
        }
        for (i, picture) in state.pictures.drain(..) {
            state.hits[i].1 = Some(ctx.load_texture(format!("found {i}"), picture, TextureOptions::LINEAR));
        }
        let (mut start, mut wanted, mut close) = (false, None, false);
        let modal = Modal::new(Id::unique("search online")).frame(theme::dialog()).show(ctx, |ui| {
            ui.set_width(640.0);
            ui.label(RichText::new("Search for pictures").size(18.0));
            ui.label("Wallhaven pictures belong to their authors; most NASA pictures are free to use.");
            ui.add_space(6.0);
            theme::choice(ui, "Search in", &mut state.site, &[(Site::Wallhaven, "Wallhaven"), (Site::Nasa, "NASA")]);
            ui.horizontal(|ui| {
                let field = TextEdit::singleline(&mut state.words).hint_text("mountains, nebula, city").desired_width(400.0);
                let entered = ui.add(field).lost_focus() && ui.input(|i| i.key_pressed(eframe::egui::Key::Enter));
                start = theme::key(ui, "Search", Key::Signal).clicked() || entered;
            });
            if !state.said.is_empty() {
                ui.label(RichText::new(&state.said).color(theme::MUTED));
            }
            ui.add_space(8.0);
            ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (i, (hit, picture)) in state.hits.iter().enumerate() {
                        ui.allocate_ui(vec2(200.0, 160.0), |ui| {
                            ui.vertical(|ui| {
                                match picture {
                                    Some(texture) => {
                                        let (rect, _) = ui.allocate_exact_size(vec2(200.0, 112.0), Sense::hover());
                                        theme::cover(ui, rect, texture, 10.0);
                                    }
                                    None => {
                                        ui.allocate_space(vec2(200.0, 112.0));
                                    }
                                }
                                ui.add_sized([200.0, 16.0], Label::new(&hit.title).truncate());
                                let on = !state.getting;
                                if ui.add_enabled_ui(on, |ui| theme::key(ui, "Use it", Key::Plain)).inner.clicked() {
                                    wanted = Some(i);
                                }
                            });
                        });
                    }
                });
            });
            ui.add_space(8.0);
            close = theme::key(ui, "Done", Key::Plain).clicked();
        });
        if start && !state.words.trim().is_empty() {
            let (tell, told) = channel();
            let (site, words, repaint) = (state.site, state.words.clone(), ctx.clone());
            thread::spawn(move || search(site, words, tell, repaint));
            state.hits.clear();
            state.news = Some(told);
            state.getting = false;
            state.said = "Searching…".into();
        }
        if let Some(i) = wanted {
            let (tell, told) = channel();
            let (hit, repaint) = (state.hits[i].0.clone(), ctx.clone());
            thread::spawn(move || {
                let _ = tell.send(News::Got(get(&hit)));
                repaint.request_repaint();
            });
            // Thumbnails still on their way are given up.
            state.news = Some(told);
            state.getting = true;
            state.said = "Fetching the picture…".into();
        }
        if state.getting || state.news.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        if let Some((file, name)) = arrived {
            self.use_as_is(file, name);
        } else if !close && !modal.should_close() {
            self.search = Some(state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_stay_words_and_only_the_two_services_are_followed() {
        assert_eq!(encode(" a&b=c d/é "), "a%26b%3Dc%20d%2F%C3%A9");
        assert!(trusted("https://w.wallhaven.cc/full/x.jpg"));
        assert!(!trusted("http://w.wallhaven.cc/x.jpg"));
        assert!(!trusted("https://w.wallhaven.cc.example.com/x.jpg"));
        assert!(!trusted("https://user@example.com/x.jpg"));
    }

    #[test]
    fn answers_of_both_services_are_read() {
        let wall = r#"{"data":[{"id":"ab","path":"https://w.wallhaven.cc/full/ab.png",
            "thumbs":{"small":"https://th.wallhaven.cc/small/ab.jpg"}},
            {"id":"cd","path":"https://elsewhere.example/cd.jpg","thumbs":{"small":"https://th.wallhaven.cc/cd.jpg"}}]}"#;
        let found = hits(Site::Wallhaven, wall).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].title.as_str(), found[0].full[0].as_str()), ("Wallhaven ab", "https://w.wallhaven.cc/full/ab.png"));
        let nasa = r#"{"collection":{"items":[{"data":[{"title":"Moon"}],
            "links":[{"href":"https://images-assets.nasa.gov/image/m/m~thumb.jpg"}]}]}}"#;
        let found = hits(Site::Nasa, nasa).unwrap();
        assert_eq!(found[0].full[0], "https://images-assets.nasa.gov/image/m/m~large.jpg");
        assert!(hits(Site::Nasa, "nonsense").is_err());
    }

    /// Asks the real services, so it only runs when asked for.
    #[test]
    #[ignore = "needs the network"]
    fn both_services_answer_with_pictures() {
        for site in [Site::Wallhaven, Site::Nasa] {
            let answer = fetch(&address(site, "nebula"), None).unwrap();
            let found = hits(site, &String::from_utf8_lossy(&answer)).unwrap();
            assert!(!found.is_empty(), "{site:?}");
            assert!(small(&fetch(&found[0].thumb, None).unwrap()).is_some(), "{site:?}");
            let (file, _) = get(&found[0]).unwrap();
            assert!(std::fs::metadata(file).unwrap().len() > 10_000, "{site:?}");
        }
    }
}
