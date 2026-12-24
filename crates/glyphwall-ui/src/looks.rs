//! What the control deck edits, and the ready-made looks.

use glyphwall_convert::{Charset, Decoder, Fit, Options};
use glyphwall_core::ColorMode;

pub type Rgb = [u8; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Set {
    Typeset,
    Letters,
    Full,
    Symbols,
    Binary,
    Classic,
    Fine,
    Blocks,
    Dots,
    Own,
}

impl Set {
    pub const ALL: [(Set, &'static str); 10] = [
        (Set::Typeset, "ASCII art  .-=xYZ0Q@"),
        (Set::Letters, "Letters  A-Z a-z"),
        (Set::Full, "All ASCII characters"),
        (Set::Symbols, "Symbols  #/|_+"),
        (Set::Binary, "Zeros and ones"),
        (Set::Classic, "Classic  .:-=+*#%@"),
        (Set::Fine, "Fine shades of text"),
        (Set::Blocks, "Solid blocks"),
        (Set::Dots, "Braille dots"),
        (Set::Own, "My own characters"),
    ];

    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|(set, _)| *set == self).map_or("", |(_, label)| label)
    }
}

/// Everything about the look, independent of the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub set: Set,
    pub own: String,
    /// Character height in pixels at 100 % scaling.
    pub size: u16,
    /// Use the picture's colours instead of one ink.
    pub picture_colors: bool,
    pub ink: Rgb,
    pub background: Rgb,
    pub contrast: f32,
    /// -1 (darker) to 1 (brighter).
    pub brightness: f32,
    pub saturation: f32,
    pub edges: f32,
    /// Light around the characters, 0 to 1.
    pub glow: f32,
    pub invert: bool,
}

/// How the picture is placed and which part of a video is used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Framing {
    pub fit: Fit,
    pub fps: u32,
    pub start: f64,
    /// Seconds; `None` runs to the end.
    pub length: Option<f64>,
}

impl Default for Framing {
    fn default() -> Self {
        Self { fit: Fit::Cover, fps: 24, start: 0.0, length: None }
    }
}

/// The monitor a wallpaper is made for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub size: (u32, u32),
    pub scale: f32,
}

fn packed(c: Rgb) -> u32 {
    u32::from_be_bytes([0, c[0], c[1], c[2]])
}

pub fn luma(c: Rgb) -> f32 {
    (0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32) / 255.0
}

impl Style {
    /// Whether outlines can steer the choice of characters.
    pub fn follows_edges(&self) -> bool {
        matches!(self.set, Set::Typeset | Set::Letters | Set::Full | Set::Symbols | Set::Binary | Set::Own)
    }

    fn charset(&self) -> Charset {
        match self.set {
            Set::Typeset => Charset::typeset(),
            Set::Letters => Charset::letters(),
            Set::Full => Charset::full_ascii(),
            Set::Symbols => Charset::symbols(),
            Set::Binary => Charset::Match("01".into()),
            Set::Classic => Charset::Ascii,
            Set::Fine => Charset::Dense,
            Set::Blocks => Charset::Blocks,
            Set::Dots => Charset::Braille,
            Set::Own => Charset::Match(self.own.clone()),
        }
    }

    /// Cell size on a screen. Letters are a little wider than half their height.
    pub fn cell(&self, scale: f32) -> (u16, u16) {
        let height = (self.size as f32 * scale).round().max(6.0);
        let width = match self.set {
            Set::Dots | Set::Blocks => height / 2.0,
            _ => height * 0.56,
        };
        (width.round() as u16, height as u16)
    }

    pub fn options(&self, framing: &Framing, screen: Screen) -> Options {
        let color = if self.picture_colors {
            ColorMode::Full
        } else if luma(self.ink) > luma(self.background) {
            // Light on dark: characters also dim with the picture.
            ColorMode::Tinted
        } else {
            ColorMode::Mono
        };
        Options {
            canvas: screen.size,
            cell: self.cell(screen.scale),
            charset: self.charset(),
            color,
            tint: packed(self.ink),
            background: packed(self.background),
            fit: framing.fit,
            gamma: 2f32.powf(-1.5 * self.brightness),
            contrast: self.contrast,
            invert: self.invert,
            saturation: self.saturation,
            edges: self.edges,
            glow: self.glow,
            fps: framing.fps,
            start_secs: framing.start,
            max_secs: framing.length,
            ..Options::default()
        }
    }
}

/// For the first look at a file: whole frames from the decoders in Windows where possible.
pub fn preview_options(options: &Options) -> Options {
    Options { decoder: Decoder::MediaFoundation, fps: options.fps.min(15), ..options.clone() }
}

const BASE: Style = Style {
    set: Set::Typeset,
    own: String::new(),
    size: 14,
    picture_colors: true,
    ink: [255, 255, 255],
    background: [0, 0, 0],
    contrast: 1.1,
    brightness: 0.15,
    saturation: 1.3,
    edges: 0.6,
    glow: 0.75,
    invert: false,
};

/// The ready-made looks, in the order of the rack.
pub fn looks() -> Vec<(&'static str, Style)> {
    let ink = |ink: Rgb, background: Rgb| Style { picture_colors: false, ink, background, ..BASE };
    vec![
        ("Type case", BASE),
        ("Letterset", Style { set: Set::Letters, ..BASE }),
        ("Neon", Style { set: Set::Full, size: 12, contrast: 1.25, saturation: 1.7, glow: 1.0, ..BASE }),
        ("Night code", Style { set: Set::Full, size: 10, contrast: 1.2, saturation: 1.5, glow: 0.25, ..BASE }),
        ("Big type", Style { size: 24, saturation: 1.4, brightness: 0.25, ..BASE }),
        ("Phosphor", Style { size: 14, contrast: 1.3, ..ink([72, 255, 130], [2, 12, 6]) }),
        ("Amber", Style { set: Set::Full, contrast: 1.3, ..ink([255, 176, 32], [16, 8, 0]) }),
        ("Bits", Style { set: Set::Binary, size: 12, brightness: 0.3, ..BASE }),
        ("Typewriter", Style { invert: true, brightness: 0.3, glow: 0.0, ..ink([28, 26, 24], [240, 234, 220]) }),
        ("Carbon copy", Style { invert: true, brightness: 0.3, glow: 0.0, size: 12, ..ink([38, 58, 150], [232, 235, 240]) }),
        ("Blueprint", Style { set: Set::Symbols, edges: 1.0, contrast: 1.4, ..ink([214, 232, 255], [12, 40, 92]) }),
        ("Classic", Style { set: Set::Classic, size: 12, ..BASE }),
        ("Mosaic", Style { set: Set::Blocks, size: 14, ..BASE }),
        ("Pinpoint", Style { set: Set::Dots, size: 12, ..BASE }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphwall_convert::Sketch;

    #[test]
    fn every_look_and_set_works_at_every_scale() {
        for (name, look) in looks() {
            for (set, _) in Set::ALL {
                let style = Style { set, own: "hello".into(), ..look.clone() };
                for (size, scale) in [((1920, 1080), 1.0), ((3840, 2160), 1.5), ((1080, 1920), 2.25)] {
                    let options = style.options(&Framing::default(), Screen { size, scale });
                    if let Err(e) = Sketch::new(&options) {
                        panic!("{name} with {set:?} at {scale}: {e}");
                    }
                }
            }
        }
    }

    #[test]
    fn ink_on_paper_keeps_its_color() {
        let modes = |name: &str| {
            let style = looks().into_iter().find(|l| l.0 == name).unwrap().1;
            style.options(&Framing::default(), Screen { size: (800, 600), scale: 1.0 }).color
        };
        assert_eq!(modes("Typewriter"), ColorMode::Mono);
        assert_eq!(modes("Phosphor"), ColorMode::Tinted);
        assert_eq!(modes("Letterset"), ColorMode::Full);
    }
}
