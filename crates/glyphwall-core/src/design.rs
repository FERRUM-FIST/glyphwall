//! A wallpaper made in the editor (`.gscene`): a picture with effects, mouse reactions, a clock and
//! a line of text. One `key = value` per line; unknown keys and bad values keep the default.

use crate::config::{parse_color, Paths};
use crate::mouse::Mouse;
use std::io;
use std::path::{Component, Path, PathBuf};

pub const EXTENSION: &str = "gscene";

/// Where the clock or the text stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Spot {
    #[default]
    Off,
    TopLeft,
    Top,
    Center,
    BottomRight,
    TopRight,
    BottomLeft,
    Bottom,
}

impl Spot {
    pub const ALL: [(Spot, &'static str, &'static str); 8] = [
        (Spot::Off, "off", "Hidden"),
        (Spot::TopLeft, "top-left", "Top left"),
        (Spot::Top, "top", "Top"),
        (Spot::Center, "center", "Centre"),
        (Spot::BottomRight, "bottom-right", "Bottom right"),
        (Spot::TopRight, "top-right", "Top right"),
        (Spot::BottomLeft, "bottom-left", "Bottom left"),
        (Spot::Bottom, "bottom", "Bottom"),
    ];

    pub fn id(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    fn parse(s: &str) -> Option<Self> {
        Self::ALL.iter().find(|c| c.1 == s).map(|c| c.0)
    }
}

/// The lettering of the clock and the text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Font {
    #[default]
    Light,
    Bold,
    Serif,
    Mono,
    Condensed,
}

impl Font {
    /// `(font, name in the file, label, Windows face, weight)`
    pub const ALL: [(Font, &'static str, &'static str, &'static str, i32); 5] = [
        (Font::Light, "light", "Light", "Segoe UI", 300),
        (Font::Bold, "bold", "Bold", "Segoe UI", 700),
        (Font::Serif, "serif", "Serif", "Georgia", 400),
        (Font::Mono, "mono", "Mono", "Consolas", 400),
        (Font::Condensed, "condensed", "Condensed", "Bahnschrift", 400),
    ];
}

/// How the clock is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClockStyle {
    /// Digits of clear glass that bend the picture behind them.
    #[default]
    Glass,
    Neon,
    Shine,
    Plain,
}

impl ClockStyle {
    /// `(style, name in the file, label)`, in the order the shader numbers them.
    pub const ALL: [(ClockStyle, &'static str, &'static str); 4] = [
        (ClockStyle::Glass, "glass", "Liquid glass"),
        (ClockStyle::Neon, "neon", "Neon pulse"),
        (ClockStyle::Shine, "shine", "Light sweep"),
        (ClockStyle::Plain, "plain", "Plain"),
    ];
}

/// One name, range and default for every number, so reading, writing and the editor agree.
macro_rules! numbers {
    ($(($field:ident, $low:expr, $high:expr, $start:expr),)*) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct Design {
            /// The picture, relative to the scene file.
            pub image: String,
            $(pub $field: f32,)*
            pub particle_color: u32,
            pub clock: Spot,
            pub clock_color: u32,
            pub clock_style: ClockStyle,
            pub date: bool,
            pub seconds: bool,
            /// A twelve-hour clock.
            pub half_day: bool,
            pub font: Font,
            /// A line of the user's own.
            pub text: String,
            pub text_at: Spot,
            pub text_color: u32,
        }

        impl Default for Design {
            /// The picture as it is.
            fn default() -> Self {
                Self {
                    image: String::new(),
                    $($field: $start,)*
                    particle_color: 0xff_ff_ff,
                    clock: Spot::Off,
                    clock_color: 0xff_ff_ff,
                    clock_style: ClockStyle::default(),
                    date: true,
                    seconds: false,
                    half_day: false,
                    font: Font::Light,
                    text: String::new(),
                    text_at: Spot::Bottom,
                    text_color: 0xff_ff_ff,
                }
            }
        }

        impl Design {
            fn numbers(&self) -> impl Iterator<Item = (&'static str, f32)> {
                [$((stringify!($field), self.$field),)*].into_iter()
            }

            fn set_number(&mut self, key: &str, value: f32) -> bool {
                match key {
                    $(stringify!($field) => self.$field = value.clamp($low, $high),)*
                    _ => return false,
                }
                true
            }
        }
    };
}

numbers! {
    (brightness, 0.3, 1.7, 1.0),
    (contrast, 0.5, 1.5, 1.0),
    (saturation, 0.0, 2.0, 1.0),
    (hue, -180.0, 180.0, 0.0),
    (warmth, -1.0, 1.0, 0.0),
    (vignette, 0.0, 1.0, 0.0),
    // Framing.
    (zoom, 1.0, 2.0, 1.0),
    (pan_x, -1.0, 1.0, 0.0),
    (pan_y, -1.0, 1.0, 0.0),
    (drift, 0.0, 1.0, 0.0),
    // Light.
    (flow, 0.0, 1.0, 0.0),
    (glow, 0.0, 1.0, 0.0),
    (rays, 0.0, 1.0, 0.0),
    (sweep, 0.0, 1.0, 0.0),
    // In the air.
    (dust, 0.0, 1.0, 0.0),
    (snow, 0.0, 1.0, 0.0),
    (rain, 0.0, 1.0, 0.0),
    (fireflies, 0.0, 1.0, 0.0),
    // Film.
    (grain, 0.0, 1.0, 0.0),
    (aberration, 0.0, 1.0, 0.0),
    // Mouse.
    (parallax, 0.0, 1.0, 0.0),
    (spotlight, 0.0, 1.0, 0.0),
    (ripples, 0.0, 1.0, 0.0),
    (smoothing, 0.0, 1.0, 0.4),
    (clock_size, 0.5, 2.5, 1.0),
    (text_size, 0.5, 3.0, 1.0),
}

impl Design {
    pub fn parse(text: &str) -> Self {
        let mut d = Self::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let (key, value) = (key.trim(), value.trim());
            if let Some(v) = value.parse::<f32>().ok().filter(|v| v.is_finite()) {
                if d.set_number(key, v) {
                    continue;
                }
            }
            let color = || parse_color(value).flatten();
            match key {
                "image" => d.image = value.into(),
                "clock" => d.clock = Spot::parse(value).unwrap_or(d.clock),
                "text_at" => d.text_at = Spot::parse(value).unwrap_or(d.text_at),
                "clock_color" => d.clock_color = color().unwrap_or(d.clock_color),
                "text_color" => d.text_color = color().unwrap_or(d.text_color),
                "particle_color" => d.particle_color = color().unwrap_or(d.particle_color),
                "date" => d.date = value != "false",
                "seconds" => d.seconds = value == "true",
                "half_day" => d.half_day = value == "true",
                "font" => d.font = Font::ALL.iter().find(|f| f.1 == value).map_or(d.font, |f| f.0),
                "text" => d.text = value.chars().take(80).collect(),
                "clock_style" => {
                    d.clock_style = ClockStyle::ALL.iter().find(|s| s.1 == value).map_or(d.clock_style, |s| s.0)
                }
                _ => {}
            }
        }
        d
    }

    pub fn text(&self) -> String {
        let mut out = format!("image = {}\n", self.image);
        for (name, value) in self.numbers() {
            out += &format!("{name} = {value}\n");
        }
        let line: String = self.text.chars().filter(|c| !c.is_control()).collect();
        out + &format!(
            "particle_color = #{:06x}\nclock = {}\nclock_color = #{:06x}\ndate = {}\nseconds = {}\n\
             half_day = {}\nfont = {}\nclock_style = {}\ntext = {line}\ntext_at = {}\ntext_color = #{:06x}\n",
            self.particle_color,
            self.clock.id(),
            self.clock_color,
            self.date,
            self.seconds,
            self.half_day,
            Font::ALL[self.font as usize].1,
            ClockStyle::ALL[self.clock_style as usize].1,
            self.text_at.id(),
            self.text_color,
        )
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        Ok(Self::parse(&std::fs::read_to_string(path)?))
    }

    /// Where the picture is, for the scene saved at `scene`.
    pub fn image_path(&self, scene: &Path) -> PathBuf {
        // A shared scene must not reach outside its own folder, least of all to another computer.
        let written = Path::new(&self.image);
        let inside = written.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        let safe = if inside { written } else { Path::new(written.file_name().unwrap_or_default()) };
        scene.parent().unwrap_or(Path::new("")).join(safe)
    }

    /// True when the picture changes with time alone.
    pub fn moves(&self) -> bool {
        let d = self;
        [d.drift, d.flow, d.glow, d.rays, d.sweep, d.dust, d.snow, d.rain, d.fireflies, d.grain]
            .iter()
            .any(|v| *v > 0.0)
            || (d.clock != Spot::Off && d.clock_style != ClockStyle::Plain)
    }

    /// The reactions for a picture or video that has no scene of its own.
    pub fn for_mouse(mouse: Mouse) -> Self {
        let mut d = Self::default();
        let all = mouse == Mouse::All;
        if all || mouse == Mouse::Depth {
            d.parallax = 0.5;
        }
        if all || matches!(mouse, Mouse::Spotlight | Mouse::Trail | Mouse::Scatter) {
            d.spotlight = 0.5;
        }
        if all || matches!(mouse, Mouse::Ripples | Mouse::Trail | Mouse::Scatter) {
            d.ripples = 1.0;
        }
        d
    }

    /// Looks to start from. Framing, clock place and text are left as they are.
    pub const PRESETS: [&'static str; 7] =
        ["Clean", "Showroom", "Rainy night", "Snowfall", "Fireflies", "Retro film", "Daydream"];

    pub fn preset(&self, name: &str) -> Self {
        let mut d = Self {
            image: self.image.clone(),
            zoom: self.zoom,
            pan_x: self.pan_x,
            pan_y: self.pan_y,
            clock: self.clock,
            clock_size: self.clock_size,
            clock_color: self.clock_color,
            clock_style: self.clock_style,
            date: self.date,
            seconds: self.seconds,
            half_day: self.half_day,
            font: self.font,
            text: self.text.clone(),
            text_at: self.text_at,
            text_size: self.text_size,
            text_color: self.text_color,
            parallax: 0.5,
            spotlight: 0.35,
            ripples: 0.8,
            ..Self::default()
        };
        match name {
            "Showroom" => (d.sweep, d.glow, d.dust, d.contrast, d.vignette) = (0.6, 0.3, 0.2, 1.08, 0.35),
            "Rainy night" => {
                (d.rain, d.brightness, d.warmth, d.saturation, d.vignette, d.glow) = (0.7, 0.75, -0.45, 0.85, 0.5, 0.35)
            }
            "Snowfall" => (d.snow, d.warmth, d.brightness, d.drift) = (0.7, -0.3, 1.05, 0.3),
            "Fireflies" => {
                (d.fireflies, d.brightness, d.warmth, d.vignette, d.drift) = (0.8, 0.8, 0.2, 0.45, 0.3);
                d.particle_color = 0xffd070;
            }
            "Retro film" => {
                (d.grain, d.aberration, d.warmth, d.saturation, d.contrast, d.vignette) = (0.5, 0.5, 0.4, 0.8, 1.1, 0.55)
            }
            "Daydream" => (d.drift, d.rays, d.dust, d.glow, d.brightness) = (0.6, 0.55, 0.35, 0.4, 1.05),
            _ => {}
        }
        d
    }
}

/// Where scenes keep their own copy of a picture, inside the library.
const IMAGES: &str = "scene-images";

/// A free file name for a scene's picture.
pub fn new_image(paths: &Paths, name: &str, extension: &str) -> io::Result<PathBuf> {
    let folder = paths.library().join(IMAGES);
    std::fs::create_dir_all(&folder)?;
    let stem = paths.new_file(name, extension);
    let stem = stem.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let candidate = |n: u32| match n {
        1 => folder.join(format!("{stem}.{extension}")),
        n => folder.join(format!("{stem} ({n}).{extension}")),
    };
    Ok((1..).map(candidate).find(|p| !p.exists()).unwrap_or_else(|| candidate(1)))
}

/// Writes a scene over `existing`, or under a new name. The picture is copied into the library
/// unless it is there already, so moving the original changes nothing.
pub fn save(paths: &Paths, name: &str, design: &Design, picture: &Path, existing: Option<&Path>) -> io::Result<PathBuf> {
    std::fs::create_dir_all(paths.library())?;
    let scene = existing.map_or_else(|| paths.new_file(name, EXTENSION), Path::to_path_buf);
    let folder = paths.library().join(IMAGES);
    let kept = if picture.parent() == Some(folder.as_path()) {
        picture.to_path_buf()
    } else {
        let extension = picture.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        let copy = new_image(paths, name, &extension)?;
        std::fs::copy(picture, &copy)?;
        copy
    };
    let file = kept.file_name().unwrap_or_default().to_string_lossy();
    let design = Design { image: format!("{IMAGES}/{file}"), ..design.clone() };
    std::fs::write(&scene, design.text())?;
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_cannot_reach_outside_its_folder() {
        let scene = Path::new("C:/walls/a.gscene");
        for image in [r"\\host\share\x.jpg", r"C:\secret\x.jpg", "../../x.jpg"] {
            let design = Design { image: image.into(), ..Design::default() };
            assert_eq!(design.image_path(scene), Path::new("C:/walls").join("x.jpg"), "{image}");
        }
    }

    #[test]
    fn a_scene_survives_saving_and_shrugs_off_nonsense() {
        let d = Design {
            image: "a b.jpg".into(),
            hue: -40.0,
            dust: 0.5,
            snow: 1.0,
            clock: Spot::TopRight,
            clock_color: 0xff8800,
            date: false,
            seconds: true,
            font: Font::Serif,
            text: "Drive = fun".into(),
            ..Default::default()
        };
        assert_eq!(Design::parse(&d.text()), d);
        let bad = Design::parse("dust = 99\nflow = NaN\nclock = sideways\nwhat = 1\njunk");
        assert_eq!(bad, Design { dust: 1.0, ..Default::default() });
    }

    #[test]
    fn presets_change_the_look_and_keep_the_layout() {
        let mine = Design { zoom: 1.5, clock: Spot::Top, clock_style: ClockStyle::Plain, text: "hi".into(), ..Default::default() };
        for name in Design::PRESETS {
            let d = mine.preset(name);
            assert_eq!((d.zoom, d.clock, d.text.as_str()), (1.5, Spot::Top, "hi"), "{name}");
            assert_eq!(Design::parse(&d.text()), d, "{name} stays within range");
        }
        assert!(mine.preset("Rainy night").rain > 0.0 && !mine.preset("Clean").moves());
    }
}
