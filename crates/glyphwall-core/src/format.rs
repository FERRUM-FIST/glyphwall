//! On-disk layout of `.gwall` files (all integers little-endian).
//!
//! ```text
//! 0    header        80 bytes, CRC-protected
//! 80   glyph table   glyph_count x u32 code points, CRC-protected
//! ..   frames        independent RLE payloads, one CRC each
//! ..   frame index   frame_count x 24 bytes, CRC-protected, last thing in the file
//! ```
//!
//! Since version 2 every payload is DEFLATE-compressed. Inside, a frame holds one length-prefixed RLE stream per plane: glyph indices first, then either
//! nothing (mono), one luma plane (tinted) or the low and high RGB565 bytes (full colour).
//!
//! Consecutive identical frames are never stored: the writer lengthens the previous frame instead,
//! so every frame boundary in a file is a real visual change and playback can sleep in between.

use std::{fmt, io};

pub const MAGIC: [u8; 4] = *b"GWAL";
pub const VERSION: u16 = 2;
/// The first version stored payloads as they are. Still readable.
pub const VERSION_PLAIN: u16 = 1;
/// Glow of full-colour files that do not say how much they want.
pub const DEFAULT_GLOW: f32 = 0.75;
pub const HEADER_LEN: usize = 80;
pub const INDEX_ENTRY_LEN: usize = 24;
pub const FLAG_LOOP: u16 = 1;

pub const MAX_SIDE: u16 = 4096;
pub const MAX_CELLS: usize = 1 << 20;
pub const MAX_FRAMES: u32 = 1 << 22;
pub const MAX_GLYPHS: usize = 256;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// The file is not a `.gwall` file at all.
    BadMagic,
    UnsupportedVersion(u16),
    /// A checksum did not match; names the damaged section.
    Checksum(&'static str),
    /// Structurally invalid data; names the offending part.
    Corrupt(&'static str),
    /// The caller asked for something the format cannot express.
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::BadMagic => f.write_str("not a .gwall file"),
            Error::UnsupportedVersion(v) => write!(f, "unsupported .gwall version {v}"),
            Error::Checksum(what) => write!(f, "checksum mismatch in {what}"),
            Error::Corrupt(what) => write!(f, "corrupt {what}"),
            Error::Invalid(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ColorMode {
    /// Glyphs only, one ink colour on (by default) true black.
    Mono = 0,
    /// Glyph plus 8-bit luma, multiplied by the ink colour.
    Tinted = 1,
    /// Glyph plus RGB565.
    Full = 2,
}

impl ColorMode {
    pub fn planes(self) -> usize {
        self as usize + 1
    }

    /// Whether two inks are too similar for the difference to be worth storing.
    pub fn close(self, a: u16, b: u16) -> bool {
        let near = |shift: u32, mask: u16, limit: u16| (a >> shift & mask).abs_diff(b >> shift & mask) <= limit;
        match self {
            Self::Mono => true,
            Self::Tinted => a.abs_diff(b) <= 6,
            Self::Full => near(11, 31, 1) && near(5, 63, 2) && near(0, 31, 1),
        }
    }

    fn from_u8(v: u8) -> Option<Self> {
        [Self::Mono, Self::Tinted, Self::Full].into_iter().find(|m| *m as u8 == v)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameKind {
    Key = 0,
    Delta = 1,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub version: u16,
    pub looping: bool,
    pub color: ColorMode,
    pub cols: u16,
    pub rows: u16,
    /// Nominal cell size in pixels; at runtime only the aspect ratio matters.
    pub cell_w: u16,
    pub cell_h: u16,
    pub frame_count: u32,
    pub glyph_count: u16,
    pub keyframe_interval: u16,
    /// Ink colour, `0x00RRGGBB`.
    pub tint: u32,
    /// Background colour, `0x00RRGGBB`. Zero is true black.
    pub background: u32,
    /// How much light spills from the characters into the space around them, 0..=1.
    pub glow: f32,
    pub index_offset: u64,
    /// Largest frame payload, so a streaming reader can size its one buffer up front.
    pub max_frame_len: u32,
    /// The same before compression.
    pub max_raw_len: u32,
    pub glyphs_crc: u32,
    pub index_crc: u32,
}

impl Header {
    pub fn cells(&self) -> usize {
        self.cols as usize * self.rows as usize
    }

    pub fn index_len(&self) -> usize {
        self.frame_count as usize * INDEX_ENTRY_LEN
    }

    pub fn glyph_table_len(&self) -> usize {
        self.glyph_count as usize * 4
    }

    /// Upper bound for any legitimate payload of this geometry.
    pub fn frame_len_limit(&self) -> usize {
        self.color.planes() * (self.cells() * 2 + 16)
    }

    /// Compression makes data that has no pattern a little longer.
    fn stored_len_limit(&self) -> usize {
        self.frame_len_limit() + self.frame_len_limit() / 1000 + 64
    }

    pub fn to_bytes(&self) -> [u8; HEADER_LEN] {
        let mut b = [0u8; HEADER_LEN];
        let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
        put(0, &MAGIC);
        put(4, &self.version.to_le_bytes());
        put(6, &(HEADER_LEN as u16).to_le_bytes());
        put(8, &(if self.looping { FLAG_LOOP } else { 0 }).to_le_bytes());
        put(10, &[self.color as u8]);
        // Zero is what files from before the glow have here.
        if self.version != VERSION_PLAIN {
            put(11, &[1 + (self.glow.clamp(0.0, 1.0) * 254.0).round() as u8]);
        }
        put(12, &self.cols.to_le_bytes());
        put(14, &self.rows.to_le_bytes());
        put(16, &self.cell_w.to_le_bytes());
        put(18, &self.cell_h.to_le_bytes());
        put(20, &self.frame_count.to_le_bytes());
        put(24, &self.glyph_count.to_le_bytes());
        put(26, &self.keyframe_interval.to_le_bytes());
        put(28, &self.tint.to_le_bytes());
        put(32, &self.background.to_le_bytes());
        put(40, &self.index_offset.to_le_bytes());
        put(48, &self.max_raw_len.to_le_bytes());
        put(56, &self.max_frame_len.to_le_bytes());
        put(60, &self.glyphs_crc.to_le_bytes());
        put(64, &self.index_crc.to_le_bytes());
        let crc = crc32fast::hash(&b[..HEADER_LEN - 4]);
        b[HEADER_LEN - 4..].copy_from_slice(&crc.to_le_bytes());
        b
    }

    /// Parses and fully validates a header. `file_len` bounds every offset, so later code can index
    /// without re-checking and never allocates based on untrusted sizes.
    pub fn parse(b: &[u8; HEADER_LEN], file_len: u64) -> Result<Self> {
        if b[..4] != MAGIC {
            return Err(Error::BadMagic);
        }
        let version = u16_at(b, 4);
        if version != VERSION && version != VERSION_PLAIN {
            return Err(Error::UnsupportedVersion(version));
        }
        if u32_at(b, HEADER_LEN - 4) != crc32fast::hash(&b[..HEADER_LEN - 4]) {
            return Err(Error::Checksum("header"));
        }
        let color = ColorMode::from_u8(b[10]).ok_or(Error::Corrupt("color mode"))?;
        let h = Header {
            version,
            looping: u16_at(b, 8) & FLAG_LOOP != 0,
            color,
            cols: u16_at(b, 12),
            rows: u16_at(b, 14),
            cell_w: u16_at(b, 16),
            cell_h: u16_at(b, 18),
            frame_count: u32_at(b, 20),
            glyph_count: u16_at(b, 24),
            keyframe_interval: u16_at(b, 26),
            tint: u32_at(b, 28),
            background: u32_at(b, 32),
            glow: match b[11] {
                0 if color == ColorMode::Full => DEFAULT_GLOW,
                v => v.saturating_sub(1) as f32 / 254.0,
            },
            index_offset: u64_at(b, 40),
            max_frame_len: u32_at(b, 56),
            max_raw_len: if version == VERSION_PLAIN { 0 } else { u32_at(b, 48) },
            glyphs_crc: u32_at(b, 60),
            index_crc: u32_at(b, 64),
        };
        h.check_geometry()?;
        let ok = |cond: bool, what| if cond { Ok(()) } else { Err(Error::Corrupt(what)) };
        ok(u16_at(b, 6) as usize == HEADER_LEN, "header length")?;
        ok((1..=MAX_FRAMES).contains(&h.frame_count), "frame count")?;
        ok(h.max_frame_len as usize <= h.stored_len_limit(), "frame size limit")?;
        ok(h.max_raw_len as usize <= h.frame_len_limit(), "frame size limit")?;
        ok(h.index_offset >= (HEADER_LEN + h.glyph_table_len()) as u64, "index offset")?;
        ok(h.index_offset.checked_add(h.index_len() as u64) == Some(file_len), "file length")?;
        Ok(h)
    }

    /// Geometry limits shared by the reader and the writer.
    pub fn check_geometry(&self) -> Result<()> {
        let side = 1..=MAX_SIDE;
        if !side.contains(&self.cols) || !side.contains(&self.rows) || self.cells() > MAX_CELLS {
            return Err(Error::Corrupt("grid dimensions"));
        }
        if !(1..=256).contains(&self.cell_w) || !(1..=256).contains(&self.cell_h) {
            return Err(Error::Corrupt("cell size"));
        }
        if !(1..=MAX_GLYPHS).contains(&(self.glyph_count as usize)) {
            return Err(Error::Corrupt("glyph count"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameEntry {
    pub offset: u64,
    pub len: u32,
    pub crc: u32,
    pub duration_us: u32,
    pub kind: FrameKind,
}

impl FrameEntry {
    pub fn to_bytes(&self) -> [u8; INDEX_ENTRY_LEN] {
        let mut b = [0u8; INDEX_ENTRY_LEN];
        b[..8].copy_from_slice(&self.offset.to_le_bytes());
        b[8..12].copy_from_slice(&self.len.to_le_bytes());
        b[12..16].copy_from_slice(&self.crc.to_le_bytes());
        b[16..20].copy_from_slice(&self.duration_us.to_le_bytes());
        b[20] = self.kind as u8;
        b
    }

    pub fn parse(b: &[u8]) -> Result<Self> {
        Ok(Self {
            offset: u64_at(b, 0),
            len: u32_at(b, 8),
            crc: u32_at(b, 12),
            duration_us: u32_at(b, 16),
            kind: match b[20] {
                0 => FrameKind::Key,
                1 => FrameKind::Delta,
                _ => return Err(Error::Corrupt("frame kind")),
            },
        })
    }
}

pub(crate) fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u32_at(b, at) as u64 | (u32_at(b, at + 4) as u64) << 32
}

pub fn rgb565(rgb: [u8; 3]) -> u16 {
    (rgb[0] as u16 >> 3) << 11 | (rgb[1] as u16 >> 2) << 5 | rgb[2] as u16 >> 3
}

/// Parses `#rrggbb` / `rrggbb` into `0x00RRGGBB`.
pub fn parse_rgb(s: &str) -> Option<u32> {
    let hex = s.trim().trim_start_matches('#');
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Header {
        Header {
            version: VERSION,
            looping: true,
            color: ColorMode::Full,
            cols: 240,
            rows: 68,
            cell_w: 8,
            cell_h: 16,
            frame_count: 2,
            glyph_count: 10,
            keyframe_interval: 60,
            tint: 0x00ff_88aa,
            background: 0,
            glow: 0.5,
            index_offset: 1000,
            max_frame_len: 500,
            max_raw_len: 900,
            glyphs_crc: 1,
            index_crc: 2,
        }
    }

    const SAMPLE_LEN: u64 = 1000 + 48;

    #[test]
    fn header_round_trips() {
        assert_eq!(Header::parse(&sample().to_bytes(), SAMPLE_LEN).unwrap(), sample());
    }

    #[test]
    fn every_flipped_header_bit_is_rejected() {
        let good = sample().to_bytes();
        for bit in 0..HEADER_LEN * 8 {
            let mut bad = good;
            bad[bit / 8] ^= 1 << (bit % 8);
            assert!(Header::parse(&bad, SAMPLE_LEN).is_err(), "bit {bit}");
        }
    }

    #[test]
    fn rejects_hostile_values_even_with_a_valid_crc() {
        let bad = |edit: fn(&mut Header)| {
            let mut h = sample();
            edit(&mut h);
            Header::parse(&h.to_bytes(), SAMPLE_LEN).is_err()
        };
        assert!(bad(|h| h.cols = 0));
        assert!(bad(|h| (h.cols, h.rows) = (4096, 4096)));
        assert!(bad(|h| h.cell_h = 0));
        assert!(bad(|h| h.glyph_count = 0));
        assert!(bad(|h| h.glyph_count = 257));
        assert!(bad(|h| h.frame_count = 0));
        assert!(bad(|h| h.frame_count = u32::MAX));
        assert!(bad(|h| h.max_frame_len = u32::MAX));
        assert!(bad(|h| h.index_offset = u64::MAX - 8));
        assert!(bad(|h| h.index_offset = 10));
        assert!(Header::parse(&sample().to_bytes(), SAMPLE_LEN + 1).is_err(), "trailing data");
    }

    #[test]
    fn colors() {
        assert_eq!(rgb565([255, 255, 255]), 0xffff);
        assert_eq!(rgb565([255, 0, 0]), 0xf800);
        assert_eq!(parse_rgb("#00ff41"), Some(0x00ff41));
        assert_eq!(parse_rgb("+0ff41"), None);
        assert_eq!(parse_rgb("fff"), None);
    }
}
