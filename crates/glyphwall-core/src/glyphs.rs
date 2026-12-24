//! The fixed glyph repertoire and the single `R8` atlas it is packed into.
//!
//! Block elements and Braille are drawn geometrically so they tile without seams at any size. Text
//! glyphs come from a caller-supplied rasteriser (GDI in the daemon), which keeps fonts out of the
//! binary and gives native hinting at the exact cell size.

const ASCII: std::ops::RangeInclusive<u32> = 0x20..=0x7e;
const BLOCKS: std::ops::RangeInclusive<u32> = 0x2580..=0x259f;
const BRAILLE: std::ops::RangeInclusive<u32> = 0x2800..=0x28ff;
/// Half-width katakana, used by the rain wallpaper.
const KANA: std::ops::RangeInclusive<u32> = 0xff66..=0xff9d;

pub const ASCII_BASE: u16 = 0;
pub const BLOCK_BASE: u16 = 95;
pub const BRAILLE_BASE: u16 = BLOCK_BASE + 32;
pub const KANA_BASE: u16 = BRAILLE_BASE + 256;
pub const KANA_COUNT: u16 = 56;
pub const GLYPH_COUNT: u16 = KANA_BASE + KANA_COUNT;
pub const ATLAS_COLS: u16 = 32;
pub const ATLAS_ROWS: u16 = GLYPH_COUNT.div_ceil(ATLAS_COLS);

/// Atlas slot for a code point. Slot 0 is the space.
pub fn slot(ch: char) -> Option<u16> {
    let c = ch as u32;
    let at = |base: u16, range: std::ops::RangeInclusive<u32>| {
        range.contains(&c).then(|| base + (c - range.start()) as u16)
    };
    at(ASCII_BASE, ASCII)
        .or_else(|| at(BLOCK_BASE, BLOCKS))
        .or_else(|| at(BRAILLE_BASE, BRAILLE))
        .or_else(|| at(KANA_BASE, KANA))
}

/// The part of a cell word that holds the slot.
pub const SLOT_MASK: u32 = 0x1ff;

/// Lower half of a cell word: the slot, and above it how much light the glyph gives off (0-127).
/// The renderer turns that into a soft glow. Blocks fill their cell themselves and need none.
pub fn word(ch: char) -> Option<u16> {
    /// Coverage of the densest letters.
    const FULL: f32 = 0.42;
    let slot = slot(ch)?;
    let cover = match crate::shapes::shape(ch) {
        Some(shape) => crate::shapes::density(&shape),
        None if BRAILLE.contains(&(ch as u32)) => (ch as u32 & 0xff).count_ones() as f32 / 16.0,
        None => 0.0,
    };
    Some(slot | ((cover / FULL).min(1.0) * 127.0).round() as u16 * (SLOT_MASK as u16 + 1))
}

/// Every glyph in slot order.
pub fn all() -> impl Iterator<Item = char> {
    ASCII.chain(BLOCKS).chain(BRAILLE).chain(KANA).filter_map(char::from_u32)
}

/// Braille character for a dot mask whose bit `x + 2 * y` is the dot at column `x`, row `y`.
pub fn braille(dots: u8) -> char {
    // Unicode numbers the dots column-first, with the bottom row bolted on afterwards.
    const BIT: [u8; 8] = [0, 3, 1, 4, 2, 5, 6, 7];
    let code = (0..8).filter(|i| dots >> i & 1 != 0).fold(0u32, |acc, i| acc | 1 << BIT[i]);
    char::from_u32(0x2800 + code).expect("inside the Braille block")
}

/// A packed coverage atlas: `ATLAS_COLS x ATLAS_ROWS` cells, one byte per pixel.
pub struct Atlas {
    pub cell_w: u16,
    pub cell_h: u16,
    pub pixels: Vec<u8>,
}

impl Atlas {
    pub fn width(&self) -> u32 {
        self.cell_w as u32 * ATLAS_COLS as u32
    }

    pub fn height(&self) -> u32 {
        self.cell_h as u32 * ATLAS_ROWS as u32
    }

    /// Builds the atlas. `text` rasterises one non-geometric glyph into a zeroed, tightly packed
    /// `cell_w x cell_h` coverage buffer.
    pub fn build(cell_w: u16, cell_h: u16, mut text: impl FnMut(char, &mut [u8])) -> Self {
        let (w, h) = (cell_w as usize, cell_h as usize);
        let stride = w * ATLAS_COLS as usize;
        let mut pixels = vec![0u8; stride * h * ATLAS_ROWS as usize];
        let mut cell = vec![0u8; w * h];
        for (i, ch) in all().enumerate() {
            cell.fill(0);
            match ch as u32 {
                0x20 => {}
                c if BLOCKS.contains(&c) => draw_block(c, w, h, &mut cell),
                c if BRAILLE.contains(&c) => draw_braille(c, w, h, &mut cell),
                _ => text(ch, &mut cell),
            }
            let origin =
                (i / ATLAS_COLS as usize) * h * stride + (i % ATLAS_COLS as usize) * w;
            for (y, row) in cell.chunks_exact(w).enumerate() {
                let at = origin + y * stride;
                pixels[at..at + w].copy_from_slice(row);
            }
        }
        Self { cell_w, cell_h, pixels }
    }

    /// Coverage of one glyph, for tests and previews.
    pub fn coverage(&self, slot: u16) -> f32 {
        let (w, h) = (self.cell_w as usize, self.cell_h as usize);
        let (col, row) = ((slot % ATLAS_COLS) as usize, (slot / ATLAS_COLS) as usize);
        let sum: u32 = (0..h)
            .flat_map(|y| {
                let at = (row * h + y) * w * ATLAS_COLS as usize + col * w;
                &self.pixels[at..at + w]
            })
            .map(|&p| p as u32)
            .sum();
        sum as f32 / (255 * w * h) as f32
    }
}

/// Fills the rectangle given in fractions of the cell.
fn fill(cell: &mut [u8], w: usize, h: usize, x: [f32; 2], y: [f32; 2]) {
    let px = |f: f32, n: usize| (f * n as f32).round() as usize;
    for row in px(y[0], h)..px(y[1], h) {
        cell[row * w + px(x[0], w)..row * w + px(x[1], w)].fill(255);
    }
}

fn draw_block(c: u32, w: usize, h: usize, cell: &mut [u8]) {
    let full = [0.0, 1.0];
    match c {
        0x2580 => fill(cell, w, h, full, [0.0, 0.5]),
        0x2581..=0x2588 => fill(cell, w, h, full, [1.0 - (c - 0x2580) as f32 / 8.0, 1.0]),
        0x2589..=0x258f => fill(cell, w, h, [0.0, (0x2590 - c) as f32 / 8.0], full),
        0x2590 => fill(cell, w, h, [0.5, 1.0], full),
        // Shades are flat tones rather than stipple: no moire and it survives any scaling.
        0x2591..=0x2593 => cell.fill(((c - 0x2590) * 64) as u8),
        0x2594 => fill(cell, w, h, full, [0.0, 0.125]),
        0x2595 => fill(cell, w, h, [0.875, 1.0], full),
        _ => {
            // Quadrants; bits are upper-left, upper-right, lower-left, lower-right.
            const QUADRANTS: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
            let bits = QUADRANTS[(c - 0x2596) as usize];
            for i in (0..4).filter(|i| bits >> i & 1 != 0) {
                let (x, y) = ((i % 2) as f32 / 2.0, (i / 2) as f32 / 2.0);
                fill(cell, w, h, [x, x + 0.5], [y, y + 0.5]);
            }
        }
    }
}

fn draw_braille(c: u32, w: usize, h: usize, cell: &mut [u8]) {
    const DOTS: [(usize, usize); 8] =
        [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)];
    let (step_x, step_y) = (w as f32 / 2.0, h as f32 / 4.0);
    let radius = (step_x.min(step_y) * 0.38).max(0.5);
    for (_, (dx, dy)) in DOTS.iter().enumerate().filter(|(i, _)| (c - 0x2800) >> i & 1 != 0) {
        let (cx, cy) = ((*dx as f32 + 0.5) * step_x, (*dy as f32 + 0.5) * step_y);
        for y in 0..h {
            for x in 0..w {
                let d = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
                let cover = ((radius + 0.5 - d).clamp(0.0, 1.0) * 255.0) as u8;
                let px = &mut cell[y * w + x];
                *px = (*px).max(cover);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_dense_and_match_iteration_order() {
        assert_eq!(all().count(), GLYPH_COUNT as usize);
        for (i, ch) in all().enumerate() {
            assert_eq!(slot(ch), Some(i as u16), "{ch:?}");
        }
        assert_eq!(slot('é'), None);
        assert!(GLYPH_COUNT <= ATLAS_COLS * ATLAS_ROWS);
    }

    #[test]
    fn braille_dot_order() {
        assert_eq!(braille(0), '\u{2800}');
        assert_eq!(braille(0b0000_0001), '⠁');
        assert_eq!(braille(0b0000_0010), '⠈');
        assert_eq!(braille(0b0100_0000), '⡀');
        assert_eq!(braille(0xff), '⣿');
    }

    #[test]
    fn geometric_glyphs_have_the_expected_coverage() {
        let atlas = Atlas::build(8, 16, |_, _| {});
        let cover = |c| atlas.coverage(slot(c).unwrap());
        assert_eq!(cover(' '), 0.0);
        assert_eq!(cover('█'), 1.0);
        for c in ['▀', '▄', '▌', '▐', '▞', '▚'] {
            assert_eq!(cover(c), 0.5, "{c}");
        }
        for c in ['▙', '▛', '▜', '▟'] {
            assert_eq!(cover(c), 0.75, "{c}");
        }
        for c in ['▖', '▗', '▘', '▝'] {
            assert_eq!(cover(c), 0.25, "{c}");
        }
        assert!(cover('░') < cover('▒') && cover('▒') < cover('▓'));
        assert!(cover('⠁') > 0.0 && cover('⠁') < cover('⣿'));
        assert_eq!(cover('\u{2800}'), 0.0);
    }

    #[test]
    fn odd_cell_sizes_do_not_panic() {
        for (w, h) in [(1, 1), (3, 5), (7, 15), (33, 61)] {
            Atlas::build(w, h, |_, cell| cell.fill(1));
        }
    }
}
