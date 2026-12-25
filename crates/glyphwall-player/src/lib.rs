//! Pictures, videos and editor scenes on the desktop. Video is decoded by the graphics card through
//! the media engine in Windows; one small shader adds the effects, mouse reactions and clock.
//! A still picture with none of those is drawn once and then costs nothing.

#![cfg(windows)]

mod face;
mod live;
mod picture;
mod stage;
mod video;

pub use live::{Live, Pointer};
pub use picture::{Frame, Picture};
pub use stage::{Stage, Uniforms};
pub use video::{Video, VideoEvent};

use windows::core::Result;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;

/// The part of a `source` sized picture that fills `room` without bending it: (x, y, width, height).
pub fn cover(source: (u32, u32), room: (u32, u32)) -> (u32, u32, u32, u32) {
    let (w, h) = (source.0.max(1) as u64, source.1.max(1) as u64);
    let (rw, rh) = (room.0.max(1) as u64, room.1.max(1) as u64);
    let (cw, ch) = if w * rh > h * rw { ((h * rw / rh).max(1), h) } else { (w, (w * rh / rw).max(1)) };
    (((w - cw) / 2) as u32, ((h - ch) / 2) as u32, cw as u32, ch as u32)
}

/// Where a screen lies on a picture that is stretched over several: its corner within all of them
/// together and their size. A screen on its own is its own whole canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub at: (u32, u32),
    pub canvas: (u32, u32),
}

impl Span {
    pub fn alone(room: (u32, u32)) -> Self {
        Self { at: (0, 0), canvas: room }
    }

    /// The part of `source` that a screen of `room` pixels shows.
    pub fn part(&self, source: (u32, u32), room: (u32, u32)) -> (u32, u32, u32, u32) {
        let (x, y, w, h) = cover(source, self.canvas);
        let scale = |v: u32, by: u32, of: u32| (u64::from(v) * u64::from(by) / u64::from(of.max(1))) as u32;
        let (cw, ch) = self.canvas;
        (
            x + scale(self.at.0, w, cw),
            y + scale(self.at.1, h, ch),
            scale(room.0, w, cw).clamp(1, w),
            scale(room.1, h, ch).clamp(1, h),
        )
    }
}

fn device(flags: D3D11_CREATE_DEVICE_FLAG) -> Result<ID3D11Device> {
    let mut device = None;
    // SAFETY: the output lives for the duration of the call.
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | flags,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    Ok(device.expect("set on success"))
}

#[cfg(test)]
mod tests {
    use super::cover;

    #[test]
    fn covering_crops_the_long_side_and_keeps_the_middle() {
        assert_eq!(cover((1920, 1080), (1920, 1080)), (0, 0, 1920, 1080));
        assert_eq!(cover((1000, 1000), (1920, 1080)), (0, 219, 1000, 562));
        assert_eq!(cover((3000, 1000), (1000, 1000)), (1000, 0, 1000, 1000));
        assert_eq!(cover((0, 0), (10, 10)), (0, 0, 1, 1));
    }
}
