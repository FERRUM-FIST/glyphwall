//! Platform-neutral heart of GlyphWall.
//!
//! Nothing in here decodes images or video: the always-on daemon links this crate, and the only
//! thing it ever has to understand is the pre-baked `.gwall` format.

pub mod effect;
pub mod cache;
pub mod config;
pub mod design;
pub mod format;
pub mod glyphs;
pub mod hotkey;
pub mod interaction;
pub mod logo;
pub mod mouse;
pub mod meter;
pub mod occlusion;
pub mod player;
pub mod playlist;
pub mod policy;
pub mod reader;
pub mod rle;
pub mod shapes;
pub mod update;
pub mod writer;

pub use hotkey::Hotkey;
pub use effect::{Bursts, Effect};
pub use interaction::Interaction;
pub use format::{ColorMode, Error, FrameKind, Header, Result};
pub use player::Player;
pub use reader::Reader;
pub use writer::{Cell, Writer};

/// Built-in GPU wallpapers, in menu order: `(id, display name)`.
pub const BUILTINS: [(&str, &str); 18] = [
    ("starfield", "Starfield"),
    ("rain", "Matrix Rain"),
    ("ripple", "Fluid Ripple"),
    ("synthwave", "Synthwave Grid"),
    ("aurora", "Northern Lights"),
    ("sea", "Moonlit Sea"),
    ("fire", "Campfire"),
    ("donut", "Spinning Donut"),
    ("galaxy", "Galaxy"),
    ("city", "Neon City"),
    ("wormhole", "Wormhole"),
    ("planet", "Blue Planet"),
    ("blackhole", "Black Hole"),
    ("sakura", "Cherry Blossom"),
    ("peaks", "Sunset Peaks"),
    ("raindrops", "Rainy Window"),
    ("jellyfish", "Jellyfish"),
    ("storm", "Thunderstorm"),
];

/// FPS caps offered by the CLI and the tray.
pub const FPS_CAPS: [u32; 5] = [10, 15, 24, 30, 60];

/// Cell sizes offered by the tray: `(cell_px, label)`. Settings accept everything in `CELL_RANGE`.
pub const CELL_SIZES: [(u16, &str); 5] =
    [(10, "Extra small"), (12, "Small"), (16, "Normal"), (20, "Large"), (28, "Extra large")];
pub const CELL_RANGE: std::ops::RangeInclusive<u16> = 8..=64;

/// Resolves a user-supplied built-in name (case-insensitive, with a few aliases) to its id.
pub fn builtin_id(name: &str) -> Option<&'static str> {
    let name = name.trim().to_ascii_lowercase();
    let name = name.strip_prefix("builtin:").unwrap_or(&name);
    let canonical = match name {
        "matrix" => "rain",
        "stars" => "starfield",
        "fluid" => "ripple",
        "grid" => "synthwave",
        "ocean" => "sea",
        "campfire" => "fire",
        "tunnel" => "wormhole",
        "earth" => "planet",
        other => other,
    };
    BUILTINS.iter().map(|(id, _)| *id).find(|id| *id == canonical)
}
