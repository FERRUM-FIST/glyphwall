//! What the wallpaper does where the mouse pointer is.

/// The discriminant is what the shader gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mouse {
    Off = 0,
    /// Glow, waves and a slight shift of the scene.
    #[default]
    All = 1,
    Spotlight = 2,
    Ripples = 3,
    Trail = 4,
    Scatter = 5,
    /// Only the shift.
    Depth = 6,
}

impl Mouse {
    /// `(effect, name in settings, label)`
    pub const ALL: [(Mouse, &'static str, &'static str); 7] = [
        (Mouse::All, "all", "Everything together"),
        (Mouse::Spotlight, "spotlight", "Spotlight"),
        (Mouse::Ripples, "ripples", "Ripples"),
        (Mouse::Trail, "trail", "Comet trail"),
        (Mouse::Scatter, "scatter", "Scatter the letters"),
        (Mouse::Depth, "depth", "Depth only"),
        (Mouse::Off, "off", "Nothing"),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, id, _)| name.eq_ignore_ascii_case(id)).map(|(m, ..)| *m)
    }

    pub fn id(self) -> &'static str {
        Self::ALL.iter().find(|(m, ..)| *m == self).map_or("off", |(_, id, _)| id)
    }

    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|(m, ..)| *m == self).map_or("Nothing", |(.., label)| label)
    }
}

/// Colours offered in the tray menu; any other can be set in the window or in `config.ini`.
pub const COLORS: [(u32, &str); 8] = [
    (0xff3b30, "Red"),
    (0xff9f0a, "Orange"),
    (0x48ff82, "Green"),
    (0x40e0ff, "Cyan"),
    (0x4a7dff, "Blue"),
    (0xb060ff, "Purple"),
    (0xff4fa8, "Pink"),
    (0xffffff, "White"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_reads_back() {
        for (mouse, id, label) in Mouse::ALL {
            assert_eq!(Mouse::parse(&id.to_uppercase()), Some(mouse));
            assert_eq!((mouse.id(), mouse.label()), (id, label));
        }
        assert_eq!(Mouse::parse("sparkle"), None);
    }
}
