//! Text glyph rasterisation through GDI: installed fonts, native hinting, nothing bundled.

use crate::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;

/// Preferred first; GDI substitutes something sensible if none is installed.
const LATIN: [&str; 2] = ["Cascadia Mono", "Consolas"];
const KANA: &str = "MS Gothic";
/// Line height of the Latin font relative to the cell. Fonts reserve room between lines; without it
/// letters fill their cells and a wall of text has no stripes. Accents would be cut, ASCII has none.
const LATIN_ZOOM: f32 = 1.25;
/// Where the Latin baseline sits in the cell, leaving just enough room for descenders.
const BASELINE: f32 = 0.80;

/// A device context with fonts and a bitmap matched to one cell size.
pub struct GlyphRasterizer {
    size: (u16, u16),
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u32,
    latin: HFONT,
    kana: HFONT,
    original: HGDIOBJ,
}

impl GlyphRasterizer {
    pub fn new(width: u16, height: u16) -> Option<Self> {
        // SAFETY: plain GDI object creation; every handle is checked or released in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let original = SelectObject(dc, bitmap);
            SetTextColor(dc, 0x00ff_ffff);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextAlign(dc, TA_LEFT | TA_TOP | TA_NOUPDATECP);
            let latin = LATIN
                .iter()
                .find(|name| is_installed(dc, name))
                .unwrap_or(&LATIN[LATIN.len() - 1]);
            Some(Self {
                size: (width, height),
                dc,
                bitmap,
                bits: bits.cast(),
                latin: create_font(latin, width, (height as f32 * LATIN_ZOOM).round() as u16),
                kana: create_font(KANA, width, height),
                original,
            })
        }
    }

    /// Draws one character and adds its coverage to `out` (`width x height` bytes).
    pub fn draw(&mut self, ch: char, out: &mut [u8]) {
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        assert_eq!(out.len(), w * h);
        let mut utf16 = [0u16; 2];
        let text = ch.encode_utf16(&mut utf16);
        let font = if ch.is_ascii() { self.latin } else { self.kana };
        // SAFETY: the DIB holds exactly w * h pixels and GdiFlush completes drawing before the read.
        unsafe {
            let pixels = std::slice::from_raw_parts_mut(self.bits, w * h);
            pixels.fill(0);
            let old = SelectObject(self.dc, font);
            let mut metrics: TEXTMETRICW = std::mem::zeroed();
            GetTextMetricsW(self.dc, &mut metrics);
            let mut extent = std::mem::zeroed();
            GetTextExtentPoint32W(self.dc, text.as_ptr(), text.len() as i32, &mut extent);
            let x = (w as i32 - extent.cx) / 2;
            let y = if ch.is_ascii() {
                (h as f32 * BASELINE).round() as i32 - metrics.tmAscent
            } else {
                (h as i32 - metrics.tmHeight) / 2
            };
            let clip = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
            ExtTextOutW(self.dc, x, y, ETO_CLIPPED, &clip, text.as_ptr(), text.len() as u32, null());
            GdiFlush();
            SelectObject(self.dc, old);
            for (dst, px) in out.iter_mut().zip(pixels) {
                *dst = (*px >> 8) as u8;
            }
        }
    }
}

impl Drop for GlyphRasterizer {
    fn drop(&mut self) {
        // SAFETY: handles created in `new`; the bitmap is deselected before deletion.
        unsafe {
            SelectObject(self.dc, self.original);
            DeleteObject(self.bitmap);
            DeleteObject(self.latin);
            DeleteObject(self.kana);
            DeleteDC(self.dc);
        }
    }
}

/// A closure in the shape the renderer wants. GDI objects live only while an atlas is being built
/// for the current size.
pub fn rasterizer() -> impl FnMut(char, u16, u16, &mut [u8]) {
    let mut current: Option<GlyphRasterizer> = None;
    move |ch, w, h, out| {
        if current.as_ref().is_none_or(|r| r.size != (w, h)) {
            current = GlyphRasterizer::new(w, h);
        }
        if let Some(raster) = &mut current {
            raster.draw(ch, out);
        }
        // The final slot of the atlas: nothing more to draw, so let go of the GDI objects.
        if glyphwall_core::glyphs::slot(ch) == Some(glyphwall_core::glyphs::GLYPH_COUNT - 1) {
            current = None;
        }
    }
}

unsafe fn create_font(name: &str, width: u16, height: u16) -> HFONT {
    let face = wide(name);
    // SAFETY: `face` is NUL-terminated and outlives the call.
    unsafe {
        CreateFontW(
            height as i32,
            width as i32,
            0,
            0,
            if height >= 14 { FW_SEMIBOLD } else { FW_NORMAL } as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_TT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            ANTIALIASED_QUALITY as u32,
            (FIXED_PITCH | FF_MODERN) as u32,
            face.as_ptr(),
        )
    }
}

unsafe fn is_installed(dc: HDC, name: &str) -> bool {
    unsafe extern "system" fn found(
        _: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        flag: isize,
    ) -> i32 {
        // SAFETY: `flag` points at the local below.
        unsafe { *(flag as *mut bool) = true };
        0
    }
    // SAFETY: synchronous enumeration with a zero-initialised, NUL-terminated query.
    unsafe {
        let mut query: LOGFONTW = std::mem::zeroed();
        query.lfCharSet = DEFAULT_CHARSET;
        for (dst, src) in query.lfFaceName.iter_mut().zip(name.encode_utf16()) {
            *dst = src;
        }
        let mut flag = false;
        EnumFontFamiliesExW(dc, &query, Some(found), &raw mut flag as isize, 0);
        flag
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphwall_core::glyphs::{slot, Atlas};

    #[test]
    fn text_glyphs_have_sensible_coverage() {
        let mut raster = rasterizer();
        let atlas = Atlas::build(8, 16, |ch, px| raster(ch, 8, 16, px));
        let cover = |c| atlas.coverage(slot(c).unwrap());
        assert_eq!(cover(' '), 0.0);
        for c in ('!'..='~').chain('\u{ff71}'..='\u{ff9d}') {
            assert!(cover(c) > 0.005, "{c:?} is blank");
            assert!(cover(c) < 0.75, "{c:?} is a solid box");
        }
        // The default ramp must get steadily denser.
        assert!(cover('.') < cover('-') && cover('-') < cover('*') && cover('*') < cover('@'));
    }
}
