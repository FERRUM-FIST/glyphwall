//! The lettering of the clock and the text, drawn with Windows' own fonts into a coverage map.

use glyphwall_core::design::{Design, Font};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, RECT, SYSTEMTIME};
use windows::Win32::Graphics::Gdi::*;

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];

/// The two lines of the clock at `now`; the second is empty without a date.
pub fn lines(now: &SYSTEMTIME, d: &Design) -> (String, String) {
    let day = match d.date {
        true => format!(
            "{}, {} {}",
            DAYS[now.wDayOfWeek as usize % 7],
            MONTHS[(now.wMonth.clamp(1, 12) - 1) as usize],
            now.wDay
        ),
        false => String::new(),
    };
    let (hour, half) = match d.half_day {
        true => ((now.wHour + 11) % 12 + 1, if now.wHour < 12 { " AM" } else { " PM" }),
        false => (now.wHour, ""),
    };
    let seconds = if d.seconds { format!(":{:02}", now.wSecond) } else { String::new() };
    (format!("{hour:02}:{:02}{seconds}{half}", now.wMinute), day)
}

/// A line in its box: the text, its top and its letter height, both in hundredths of the box.
pub type Line<'a> = (&'a str, i32, i32);

/// Coverage, one byte a pixel, of the lines in a box of `size`. `align` is -1 left, 0 middle, 1 right.
pub fn draw(size: (u32, u32), lines: &[Line], font: Font, align: i32, thick: bool) -> windows::core::Result<Vec<u8>> {
    let (w, h) = (size.0 as i32, size.1 as i32);
    let mut out = vec![0u8; (size.0 * size.1) as usize];
    let (.., face, weight) = Font::ALL[font as usize];
    let face = HSTRING::from(face);
    // Glass needs some body to show what it does.
    let weight = if thick { weight.max(600) } else { weight };
    let flags = DT_SINGLELINE | DT_NOCLIP | match align {
        -1 => DT_LEFT,
        0 => DT_CENTER,
        _ => DT_RIGHT,
    };
    // SAFETY: a memory surface of our own; every object is deselected and deleted before return.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let old = SelectObject(dc, bitmap.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00ff_ffff));
            for &(text, top, height) in lines {
            let (top, height) = (h * top / 100, h * height / 100);
            if text.is_empty() {
                continue;
            }
            let font = CreateFontW(
                -height, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY, 0, PCWSTR(face.as_ptr()),
            );
            let before = SelectObject(dc, font.into());
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            let mut area = RECT { left: 4, top, right: w - 4, bottom: h };
            DrawTextW(dc, &mut wide, &mut area, flags);
            SelectObject(dc, before);
            let _ = DeleteObject(font.into());
        }
        let _ = GdiFlush();
        let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), out.len() * 4);
        for (to, from) in out.iter_mut().zip(pixels.chunks_exact(4)) {
            *to = from[1];
        }
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
    }
    Ok(out)
}
