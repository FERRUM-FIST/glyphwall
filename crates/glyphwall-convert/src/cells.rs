//! Pixels to glyph cells.

use std::sync::OnceLock;
use crate::{Error, Options, Result};
use glyphwall_core::format::{rgb565, ColorMode, MAX_GLYPHS};
use glyphwall_core::glyphs;
use glyphwall_core::shapes::{density, shape};
use glyphwall_core::writer::Cell;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Charset {
    /// Ten-step ASCII ramp.
    Ascii,
    /// Long ASCII ramp with finer tonal steps.
    Dense,
    /// Shade blocks.
    Blocks,
    /// 2x4 dots per cell: eight times the spatial resolution.
    Braille,
    /// Custom ramp, darkest first.
    Custom(String),
    /// Any printable ASCII characters, in any order. Each cell gets the one whose ink resembles that
    /// part of the picture most, so letters follow outlines instead of only matching brightness.
    Match(String),
}

impl Charset {
    /// Upper and lower case letters, plus the few light marks that dark areas need.
    pub fn letters() -> Self {
        let letters = ('A'..='Z').chain('a'..='z').chain(".,:;'-".chars());
        Charset::Match(letters.collect())
    }

    /// All 94 visible ASCII characters.
    pub fn full_ascii() -> Self {
        Charset::Match(('!'..='~').collect())
    }

    /// The characters ASCII art is traditionally set in: an even scale from a dot to a full letter,
    /// and strokes for the outlines.
    pub fn typeset() -> Self {
        Charset::Match(".'`,:;-_=+~<>/\\|!()itlrjfxnuvczosaeXYUJCLTZ0OQmwqpdbkhMWNB#%&8@".into())
    }

    /// Punctuation only.
    pub fn symbols() -> Self {
        Charset::Match(('!'..='~').filter(|c| !c.is_ascii_alphanumeric()).collect())
    }

    /// Samples per cell, across and down.
    fn detail(&self) -> (usize, usize) {
        match self {
            Charset::Braille | Charset::Match(_) => (2, 4),
            _ => (1, 1),
        }
    }

    /// The file's glyph table. Entry 0 is always blank.
    pub fn glyphs(&self) -> Result<Vec<char>> {
        let ramp = match self {
            Charset::Ascii => " .:-=+*#%@",
            Charset::Dense => " .'`^,:;!i~+?][}{1)(|/tjrnuvczYUJCQ0OZmwqpdbkha*#MW&8%B@$",
            Charset::Blocks => " ░▒▓█",
            Charset::Braille => return Ok((0..=255).map(glyphs::braille).collect()),
            Charset::Custom(s) => s,
            Charset::Match(s) => {
                let mut chars: Vec<char> = s.chars().filter(|c| *c != ' ').collect();
                if let Some(c) = chars.iter().find(|c| shape(**c).is_none()) {
                    return Err(Error::Options(format!("{c:?} is not a plain ASCII character")));
                }
                chars.sort();
                chars.dedup();
                if chars.is_empty() {
                    return Err(Error::Options("at least one visible character is needed".into()));
                }
                chars.insert(0, ' ');
                return Ok(chars);
            }
        };
        let mut table: Vec<char> = ramp.chars().collect();
        if table.first() != Some(&' ') {
            table.insert(0, ' ');
        }
        if table.len() < 2 || table.len() > MAX_GLYPHS {
            return Err(Error::Options("a charset needs 1 to 255 visible characters".into()));
        }
        Ok(table)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// Fill the screen, cropping the overhang.
    #[default]
    Cover,
    /// Show everything, leaving background bars.
    Contain,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Rgb,
    Rgba,
    /// Media Foundation's RGB32: blue first, fourth byte undefined.
    Bgrx,
}

/// A borrowed decoded frame.
pub struct Picture<'a> {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub bottom_up: bool,
    pub layout: Layout,
    pub data: &'a [u8],
}

/// A character prepared for matching: overall density and how each part differs from it.
struct Letter {
    density: f32,
    relief: [f32; 8],
}

impl Letter {
    fn new(parts: [f32; 8]) -> Self {
        let density = density(&parts);
        Self { density, relief: parts.map(|p| p - density) }
    }
}

/// Averages pictures down to the sample grid and turns samples into cells. Buffers are reused, so
/// long videos convert without per-frame allocations.
pub struct Quantizer {
    options: Options,
    cols: usize,
    rows: usize,
    /// Samples per cell.
    sub: (usize, usize),
    ramp_len: usize,
    /// For `Charset::Match`, in the order of the glyph table.
    letters: Vec<Letter>,
    samples: Vec<[u8; 3]>,
    stable: Vec<[u8; 3]>,
    errors: Vec<f32>,
    cells: Vec<Cell>,
    primed: bool,
    /// There is a previous frame to stay close to.
    moving: bool,
}

impl Quantizer {
    pub fn new(options: &Options) -> Result<Self> {
        let (cols, rows) = options.grid()?;
        let (cols, rows) = (cols as usize, rows as usize);
        let sub = options.charset.detail();
        let glyphs = options.charset.glyphs()?;
        let letters = match options.charset {
            Charset::Match(_) => glyphs.iter().filter_map(|c| shape(*c)).map(Letter::new).collect(),
            _ => Vec::new(),
        };
        let count = cols * sub.0 * rows * sub.1;
        Ok(Self {
            ramp_len: glyphs.len(),
            letters,
            options: options.clone(),
            cols,
            rows,
            sub,
            samples: vec![[0; 3]; count],
            stable: vec![[0; 3]; count],
            errors: Vec::new(),
            cells: vec![Cell::default(); cols * rows],
            primed: false,
            moving: false,
        })
    }

    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    pub fn convert(&mut self, picture: &Picture) {
        self.sample(picture);
        self.stabilise();
        match self.options.charset {
            Charset::Braille => self.quantize_braille(),
            Charset::Match(_) => self.quantize_letters(),
            _ => self.quantize_ramp(),
        }
        self.moving = true;
    }

    /// Box-filters the picture onto the sample grid.
    fn sample(&mut self, p: &Picture) {
        let (sw, sh) = (self.cols * self.sub.0, self.rows * self.sub.1);
        let grid_w = (self.cols * self.options.cell.0 as usize) as f64;
        let grid_h = (self.rows * self.options.cell.1 as usize) as f64;
        let (pw, ph) = (p.width as f64, p.height as f64);
        // Source pixels per grid pixel, per axis.
        let (rx, ry) = (pw / grid_w, ph / grid_h);
        let (rx, ry) = match self.options.fit {
            Fit::Stretch => (rx, ry),
            Fit::Cover => (rx.min(ry), rx.min(ry)),
            Fit::Contain => (rx.max(ry), rx.max(ry)),
        };
        let spans = |n: usize, ratio: f64, grid: f64, size: f64| -> Vec<(usize, usize)> {
            let origin = (size - grid * ratio) / 2.0;
            let step = grid * ratio / n as f64;
            (0..n)
                .map(|i| {
                    let (a, b) = (origin + i as f64 * step, origin + (i + 1) as f64 * step);
                    let mid = (a + b) / 2.0;
                    if mid < 0.0 || mid >= size {
                        return (0, 0);
                    }
                    let first = a.round().clamp(0.0, size - 1.0) as usize;
                    let last = b.round().clamp(0.0, size) as usize;
                    if last > first {
                        (first, last)
                    } else {
                        (mid as usize, mid as usize + 1)
                    }
                })
                .collect()
        };
        let xs = spans(sw, rx, grid_w, pw);
        let ys = spans(sh, ry, grid_h, ph);
        let (bpp, order) = match p.layout {
            Layout::Rgb => (3, [0, 1, 2]),
            Layout::Rgba => (4, [0, 1, 2]),
            Layout::Bgrx => (4, [2, 1, 0]),
        };
        let bg = self.options.background.to_be_bytes();
        let bg = [bg[1] as u32, bg[2] as u32, bg[3] as u32];
        let outside = bg.map(|c| c as u8);

        let saturation = self.options.saturation;
        by_rows(&mut self.samples, sw, |line, row| {
            let (y0, y1) = ys[line];
            for (out, &(x0, x1)) in row.iter_mut().zip(&xs) {
                if y0 == y1 || x0 == x1 {
                    *out = outside;
                    continue;
                }
                let mut sum = [0u32; 3];
                for y in y0..y1 {
                    let y = if p.bottom_up { p.height - 1 - y } else { y };
                    let line = &p.data[y * p.stride + x0 * bpp..y * p.stride + x1 * bpp];
                    if p.layout != Layout::Rgba {
                        for px in line.chunks_exact(bpp) {
                            sum[0] += px[order[0]] as u32;
                            sum[1] += px[order[1]] as u32;
                            sum[2] += px[order[2]] as u32;
                        }
                        continue;
                    }
                    for px in line.chunks_exact(bpp) {
                        let alpha = px[3] as u32;
                        for c in 0..3 {
                            sum[c] += (px[order[c]] as u32 * alpha + bg[c] * (255 - alpha)) / 255;
                        }
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as u32;
                *out = saturate(sum.map(|s| ((s + n / 2) / n) as u8), saturation);
            }
        });
    }

    /// Ignores changes below the noise threshold, so grain and compression artefacts do not make
    /// glyphs flicker or bloat the delta frames.
    fn stabilise(&mut self) {
        let limit = self.options.stability;
        for (kept, new) in self.stable.iter_mut().zip(&self.samples) {
            if !self.primed || (0..3).any(|c| kept[c].abs_diff(new[c]) > limit) {
                *kept = *new;
            }
        }
        self.primed = true;
    }

    /// Perceived brightness after contrast, gamma and inversion.
    fn tone(options: &Options, rgb: [u8; 3]) -> f32 {
        let luma = (0.2126 * rgb[0] as f32 + 0.7152 * rgb[1] as f32 + 0.0722 * rgb[2] as f32) / 255.0;
        let v = ((luma - 0.5) * options.contrast + 0.5).clamp(0.0, 1.0).powf(options.gamma);
        if options.invert {
            1.0 - v
        } else {
            v
        }
    }

    /// Picks the best looking character for every cell.
    fn quantize_letters(&mut self) {
        let sw = self.cols * 2;
        let full = self.options.color == ColorMode::Full;
        let darkest = self.letters.iter().map(|l| l.density).fold(0.0, f32::max);
        let edges = self.options.edges.clamp(0.0, 1.0);
        let (options, stable, letters, moving) = (&self.options, &self.stable, &self.letters, self.moving);
        by_rows(&mut self.cells, self.cols, |cy, row| {
            for (cx, cell) in row.iter_mut().enumerate() {
                let (mut parts, mut sum, mut weight) = ([0.0f32; 8], [0.0f32; 3], 0.0f32);
                for (i, part) in parts.iter_mut().enumerate() {
                    let rgb = stable[(cy * 4 + i / 2) * sw + cx * 2 + i % 2];
                    // Saturated colours look brighter than their luma; judging colour pictures by
                    // luma alone would leave blue skies almost empty.
                    let peak = rgb.into_iter().max().unwrap_or(0);
                    let tone = Self::tone(options, rgb);
                    *part = if full {
                        0.5 * (tone + Self::tone(options, [peak; 3]))
                    } else {
                        tone
                    };
                    // The ink takes its colour mostly from the lit parts, which it covers.
                    let w = *part + 0.02;
                    (0..3).for_each(|c| sum[c] += rgb[c] as f32 * w);
                    weight += w;
                }
                let tone = density(&parts);
                let relief = parts.map(|p| (p - tone) * 1.4 * edges);
                // Lifted, so dark areas are dim text rather than a few lonely dots; the ink colour
                // still tells how dark they are.
                let target = tone.powf(0.72) * darkest;
                let before = *cell;
                let (mut best, mut kept) = ((f32::MAX, 0), f32::MAX);
                for (i, letter) in letters.iter().enumerate() {
                    let off = letter.density - target;
                    let shape: f32 = relief.iter().zip(&letter.relief).map(|(a, b)| (a - b) * (a - b)).sum();
                    // Brightness decides in flat areas, so they become runs of one letter with
                    // clean steps between them; outlines bend the choice towards / \ | - and _.
                    let cost = 9.0 * off * off + shape * (0.02 + 0.26 * edges);
                    if cost < best.0 {
                        best = (cost, i);
                    }
                    if i == before.glyph as usize {
                        kept = cost;
                    }
                }
                // A letter stays until another one is clearly better. Without this, slow fades
                // shimmer, and every needless change also takes space in the file.
                if moving && kept < best.0 + 0.012 {
                    best.1 = before.glyph as usize;
                }
                // Never leave a cell empty that has visible light, nor put specks on true black.
                let glyph = if tone < 0.02 { 0 } else { best.1 as u8 };
                let rgb = sum.map(|s| (s / weight).round() as u8);
                let mut value = ink(options.color, glyph, rgb, tone);
                if moving && glyph == before.glyph && options.color.close(before.value, value) {
                    value = before.value;
                }
                *cell = Cell { glyph, value };
            }
        });
    }

    fn quantize_ramp(&mut self) {
        let top = (self.ramp_len - 1) as f32;
        for (cell, &rgb) in self.cells.iter_mut().zip(&self.stable) {
            let v = Self::tone(&self.options, rgb);
            let glyph = (v * top).round() as u8;
            *cell = Cell { glyph, value: ink(self.options.color, glyph, rgb, v) };
        }
    }

    fn quantize_braille(&mut self) {
        let sw = self.cols * 2;
        self.errors.clear();
        self.errors.extend(self.stable.iter().map(|&rgb| Self::tone(&self.options, rgb)));
        for cy in 0..self.rows {
            for cx in 0..self.cols {
                let (mut dots, mut tone, mut sum) = (0u8, 0.0, [0u32; 3]);
                for i in 0..8 {
                    let (x, y) = (cx * 2 + i % 2, cy * 4 + i / 2);
                    let at = y * sw + x;
                    // Ordered dithering: unlike error diffusion it does not crawl between frames.
                    const BAYER: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
                    let threshold = (BAYER[(y % 4) * 4 + x % 4] as f32 + 0.5) / 16.0;
                    if self.errors[at] > threshold {
                        dots |= 1 << i;
                    }
                    tone += self.errors[at] / 8.0;
                    (0..3).for_each(|c| sum[c] += self.stable[at][c] as u32);
                }
                self.cells[cy * self.cols + cx] = Cell {
                    glyph: dots,
                    value: ink(self.options.color, dots, sum.map(|s| (s / 8) as u8), tone),
                };
            }
        }
    }
}

/// Calls `work(row number, row)` for every row, on a few threads if there is enough to do. Half of
/// the processor at most: importing a video must not get in the way of a game.
fn by_rows<T: Send>(data: &mut [T], width: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    static THREADS: OnceLock<usize> = OnceLock::new();
    let threads = *THREADS
        .get_or_init(|| std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 6)));
    let work = &work;
    let run = move |first: usize, part: &mut [T]| {
        part.chunks_exact_mut(width).enumerate().for_each(|(i, row)| work(first + i, row));
    };
    if threads == 1 || data.len() < 4096 {
        return run(0, data);
    }
    let rows = (data.len() / width).div_ceil(threads);
    std::thread::scope(|scope| {
        let mut parts = data.chunks_mut(rows * width).enumerate();
        let own = parts.next();
        for (i, part) in parts {
            scope.spawn(move || run(i * rows, part));
        }
        if let Some((_, part)) = own {
            run(0, part);
        }
    });
}

fn saturate(rgb: [u8; 3], amount: f32) -> [u8; 3] {
    if amount == 1.0 {
        return rgb;
    }
    let grey = 0.2126 * rgb[0] as f32 + 0.7152 * rgb[1] as f32 + 0.0722 * rgb[2] as f32;
    rgb.map(|c| (grey + (c as f32 - grey) * amount).round().clamp(0.0, 255.0) as u8)
}

/// Ink for a cell. The glyph's coverage already carries part of the brightness, so the ink is lifted
/// to compensate; otherwise mid-tones would be darkened twice.
fn ink(mode: ColorMode, glyph: u8, rgb: [u8; 3], tone: f32) -> u16 {
    if glyph == 0 {
        return 0;
    }
    match mode {
        ColorMode::Mono => 0,
        ColorMode::Tinted => (tone.sqrt() * 255.0).round() as u16,
        ColorMode::Full => {
            let peak = rgb.into_iter().max().unwrap_or(0).max(1) as f32 / 255.0;
            let gain = peak.powf(0.42) / peak;
            rgb565(rgb.map(|c| (c as f32 * gain).round().min(255.0) as u8))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(charset: Charset) -> Options {
        Options { canvas: (32, 32), cell: (8, 16), charset, ..Options::default() }
    }

    fn picture(data: &[u8], width: usize) -> Picture<'_> {
        Picture {
            width,
            height: data.len() / 3 / width,
            stride: width * 3,
            bottom_up: false,
            layout: Layout::Rgb,
            data,
        }
    }

    fn glyphs_of(o: Options, p: &Picture) -> Vec<u8> {
        let mut q = Quantizer::new(&o).unwrap();
        q.convert(p);
        q.cells().iter().map(|c| c.glyph).collect()
    }

    #[test]
    fn black_is_blank_and_white_is_densest() {
        for charset in [Charset::Ascii, Charset::Dense, Charset::Blocks, Charset::Braille] {
            let top = (charset.glyphs().unwrap().len() - 1) as u8;
            let o = options(charset);
            assert_eq!(glyphs_of(o.clone(), &picture(&[0; 32 * 32 * 3], 32)), [0; 8]);
            assert_eq!(glyphs_of(o.clone(), &picture(&[255; 32 * 32 * 3], 32)), [top; 8]);
            let inverted = Options { invert: true, ..o };
            assert_eq!(glyphs_of(inverted, &picture(&[255; 32 * 32 * 3], 32)), [0; 8]);
        }
    }

    #[test]
    fn every_built_in_charset_is_in_the_atlas() {
        let sets = [Charset::typeset(), Charset::letters(), Charset::full_ascii(), Charset::symbols()];
        for charset in
            sets.into_iter().chain([Charset::Ascii, Charset::Dense, Charset::Blocks, Charset::Braille])
        {
            let table = charset.glyphs().unwrap();
            assert!(table.iter().all(|c| glyphs::slot(*c).is_some()));
            let unique: std::collections::HashSet<_> = table.iter().collect();
            assert_eq!(unique.len(), table.len(), "{charset:?} repeats a glyph");
        }
        assert_eq!(Charset::Custom("ab".into()).glyphs().unwrap(), [' ', 'a', 'b']);
        assert!(Charset::Custom(" ".into()).glyphs().is_err());
    }

    /// The character chosen for a picture of one cell, given as 2x4 parts.
    fn letter_for(set: Charset, parts: [u8; 8]) -> char {
        let o = Options { canvas: (8, 16), cell: (8, 16), edges: 1.0, charset: set.clone(), ..Options::default() };
        let data: Vec<u8> =
            (0..8 * 16).flat_map(|i| [parts[i / 32 * 2 + i % 8 / 4]; 3]).collect();
        set.glyphs().unwrap()[glyphs_of(o, &picture(&data, 8))[0] as usize]
    }

    #[test]
    fn letters_follow_outlines() {
        let set = || Charset::Match("-_LJ.'/\\|TM".into());
        assert_eq!(letter_for(set(), [0; 8]), ' ');
        assert_eq!(letter_for(set(), [255; 8]), 'M');
        assert_eq!(letter_for(set(), [200, 0, 200, 0, 200, 0, 200, 200]), 'L');
        assert_eq!(letter_for(set(), [0, 160, 0, 160, 160, 0, 160, 0]), '/');
        assert_eq!(letter_for(set(), [160, 0, 160, 0, 0, 160, 0, 160]), '\\');
        assert_eq!(letter_for(set(), [200, 200, 60, 60, 60, 60, 60, 60]), 'T');
    }

    #[test]
    fn flat_areas_become_runs_of_one_letter() {
        let o = Options { canvas: (320, 160), ..options(Charset::typeset()) };
        let halves = |dark: u8, light: u8| -> Vec<u8> {
            (0..320 * 160).flat_map(|i| [if i % 320 < 160 { dark } else { light }; 3]).collect()
        };
        let glyphs = glyphs_of(o.clone(), &picture(&halves(60, 170), 320));
        let columns = o.grid().unwrap().0 as usize;
        let kinds = |right: bool| -> std::collections::HashSet<_> {
            glyphs.iter().enumerate().filter(|(i, _)| (i % columns >= columns / 2) == right).map(|(_, g)| *g).collect()
        };
        assert_eq!((kinds(false).len(), kinds(true).len()), (1, 1));
        assert_ne!(kinds(false), kinds(true));
    }

    #[test]
    fn only_ascii_can_be_matched() {
        assert_eq!(Charset::Match("ba ab".into()).glyphs().unwrap(), [' ', 'a', 'b']);
        assert!(Charset::Match("aé".into()).glyphs().is_err());
        assert!(Charset::Match(" ".into()).glyphs().is_err());
    }

    #[test]
    fn braille_resolves_detail_inside_a_cell() {
        // Left half white: the left dot column (mask bits 0, 2, 4, 6) of every cell pair's first cell.
        let data: Vec<u8> = (0..32 * 32).flat_map(|i| [if i % 32 < 4 { 255 } else { 0 }; 3]).collect();
        let g = glyphs_of(options(Charset::Braille), &picture(&data, 32));
        assert_eq!(g, [0b0101_0101, 0, 0, 0, 0b0101_0101, 0, 0, 0]);
    }

    #[test]
    fn fit_modes() {
        // A wide picture: left and right quarters white, middle black.
        let data: Vec<u8> =
            (0..64 * 16).flat_map(|i| [if (16..48).contains(&(i % 64)) { 0 } else { 255 }; 3]).collect();
        let p = picture(&data, 64);
        let with = |fit| glyphs_of(Options { fit, ..options(Charset::Ascii) }, &p);
        assert_eq!(with(Fit::Cover), [0; 8], "cover crops to the black centre");
        assert_eq!(with(Fit::Stretch), [9, 0, 0, 9, 9, 0, 0, 9]);
        let tall = Options { canvas: (32, 64), fit: Fit::Contain, ..options(Charset::Ascii) };
        let g = glyphs_of(tall, &picture(&[255; 32 * 32 * 3], 32));
        assert_eq!(g, [[0; 4], [9; 4], [9; 4], [0; 4]].concat(), "contain leaves bars");
    }

    #[test]
    fn layouts_agree() {
        let color = |layout, data: &[u8], bottom_up| {
            let o = Options { color: ColorMode::Full, ..options(Charset::Blocks) };
            let mut q = Quantizer::new(&o).unwrap();
            let bpp = data.len() / 4;
            q.convert(&Picture { width: 2, height: 2, stride: 2 * bpp, bottom_up, layout, data });
            q.cells().to_vec()
        };
        let rgb = color(Layout::Rgb, &[200, 100, 50, 200, 100, 50, 9, 9, 200, 9, 9, 200], false);
        let bgrx = [200, 9, 9, 7, 200, 9, 9, 7, 50, 100, 200, 7, 50, 100, 200, 7];
        assert_eq!(rgb, color(Layout::Bgrx, &bgrx, true));
        let rgba = [200, 100, 50, 255, 200, 100, 50, 255, 9, 9, 200, 255, 9, 9, 200, 255];
        assert_eq!(rgb, color(Layout::Rgba, &rgba, false));
    }

    #[test]
    fn noise_below_the_threshold_is_ignored() {
        let mut q = Quantizer::new(&options(Charset::Dense)).unwrap();
        q.convert(&picture(&[100; 32 * 32 * 3], 32));
        let first = q.cells().to_vec();
        q.convert(&picture(&[105; 32 * 32 * 3], 32));
        assert_eq!(q.cells(), first);
        q.convert(&picture(&[140; 32 * 32 * 3], 32));
        assert_ne!(q.cells(), first);
    }
}
