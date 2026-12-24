//! Video decoding with the codecs that ship with Windows. Runs only inside `glyphwall convert`.

use crate::cells::{Layout, Picture};
use crate::{Decoder, Error, Options, Result, Sink};
use std::path::Path;
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
/// The graphics card halves frames as long as they stay at least this wide.
const ENOUGH: usize = 1600;

impl From<windows::core::Error> for Error {
    fn from(e: windows::core::Error) -> Self {
        let hint = match e.code() {
            MF_E_UNSUPPORTED_BYTESTREAM_TYPE | MF_E_TOPO_CODEC_NOT_FOUND | MF_E_INVALIDMEDIATYPE => {
                " (Windows has no decoder for this file; install ffmpeg and use --decoder ffmpeg)"
            }
            _ => "",
        };
        Error::Video(format!("Media Foundation: {}{hint}", e.message()))
    }
}

/// Balanced COM and Media Foundation startup.
struct Session;

impl Session {
    fn start() -> Result<Self> {
        // SAFETY: plain initialisation calls, undone in reverse order.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_LITE) {
                CoUninitialize();
                return Err(e.into());
            }
        }
        Ok(Self)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: matches the successful calls in `start`; all COM objects are gone by now.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

struct Geometry {
    /// Size of the visible picture.
    width: usize,
    height: usize,
    /// Where it starts inside the decoded frame, in pixels from the left and rows from the top.
    left: usize,
    top: usize,
    /// Rows in the decoded frame, which codecs pad to a multiple of 16.
    coded_height: usize,
    stride: usize,
    bottom_up: bool,
    frame_us: u64,
}

impl Geometry {
    /// Reads the negotiated output format.
    unsafe fn query(reader: &IMFSourceReader) -> Result<Self> {
        unsafe {
            let ty = reader.GetCurrentMediaType(VIDEO)?;
            let size = ty.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (width, height) = ((size >> 32) as usize, (size & 0xffff_ffff) as usize);
            let stride = ty.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(width as i32 * 4, |s| s as i32);
            let rate = ty.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
            let (num, den) = (rate >> 32, rate & 0xffff_ffff);
            let frame_us = if num > 0 && den > 0 { den * 1_000_000 / num } else { 33_333 };
            if width == 0 || height == 0 || (stride.unsigned_abs() as usize) < width * 4 {
                return Err(Error::Video("the decoder reported an unusable frame format".into()));
            }
            let mut geometry = Self {
                width,
                height,
                left: 0,
                top: 0,
                coded_height: height,
                stride: stride.unsigned_abs() as usize,
                bottom_up: stride < 0,
                frame_us: frame_us.max(1),
            };
            // Present whenever the padding has to be cut off, as in 1920x1088 for 1920x1080.
            let mut area = MFVideoArea::default();
            let bytes = std::slice::from_raw_parts_mut(
                (&raw mut area).cast::<u8>(),
                size_of::<MFVideoArea>(),
            );
            if ty.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None).is_ok() {
                let (x, y) = (area.OffsetX.value.max(0) as usize, area.OffsetY.value.max(0) as usize);
                let (w, h) = (area.Area.cx.max(0) as usize, area.Area.cy.max(0) as usize);
                if w > 0 && h > 0 && x + w <= width && y + h <= height {
                    (geometry.left, geometry.top) = (x, y);
                    (geometry.width, geometry.height) = (w, h);
                }
            }
            Ok(geometry)
        }
    }
}

pub fn duration(input: &Path) -> Result<f64> {
    let _session = Session::start()?;
    // SAFETY: COM calls on an interface owned by this function.
    unsafe {
        let url = HSTRING::from(std::path::absolute(input)?.as_path());
        let reader = MFCreateSourceReaderFromURL(&url, None)?;
        let source = MF_SOURCE_READER_MEDIASOURCE.0 as u32;
        let value = reader.GetPresentationAttribute(source, &MF_PD_DURATION)?;
        Ok(u64::try_from(&value)? as f64 / 1e7)
    }
}

/// Hands the graphics card to Media Foundation, for decoding, converting colours and shrinking.
unsafe fn graphics_card() -> windows::core::Result<IMFDXGIDeviceManager> {
    unsafe {
        let mut device: Option<ID3D11Device> = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
        let device = device.ok_or_else(windows::core::Error::empty)?;
        // The decoder uses the device from threads of its own.
        let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
        let (mut token, mut manager) = (0, None);
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager = manager.ok_or_else(windows::core::Error::empty)?;
        manager.ResetDevice(&device, token)?;
        Ok(manager)
    }
}

pub fn decode(input: &Path, options: &Options, sink: &mut Sink) -> Result<()> {
    let _session = Session::start()?;
    let mut done_us = 0;
    if options.decoder != Decoder::Software {
        // SAFETY: only creates objects, which outlive nothing they depend on.
        if let Ok(card) = unsafe { graphics_card() } {
            match read(input, options, Some(&card), &mut done_us, sink) {
                // Whatever the card cannot do, or stops doing half way, the processor takes over.
                Err(Error::Video(_)) => {}
                result => return result,
            }
        }
    }
    read(input, options, None, &mut done_us, sink)
}

/// Delivers every frame that ends after `done_us`, and keeps that up to date.
fn read(
    input: &Path,
    options: &Options,
    card: Option<&IMFDXGIDeviceManager>,
    done_us: &mut u64,
    sink: &mut Sink,
) -> Result<()> {
    // SAFETY: COM calls on interfaces owned by this function; locked buffers are only read within
    // the lock and within the length the lock reported.
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 3)?;
        let attributes = attributes.ok_or_else(|| Error::Video("out of memory".into()))?;
        // Lets the reader insert its YUV to RGB converter, in its version for the card or without.
        if let Some(card) = card {
            attributes.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, card)?;
            attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        } else {
            attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        }
        let url = HSTRING::from(std::path::absolute(input)?.as_path());
        let reader = MFCreateSourceReaderFromURL(&url, &attributes)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader
            .SetStreamSelection(VIDEO, true)
            .map_err(|_| Error::Video("the file has no video stream".into()))?;
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        ty.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(VIDEO, None, &ty)?;
        if card.is_some() {
            let g = Geometry::query(&reader)?;
            // Halving averages 2x2 pixels, as the converter would; other factors could skip some.
            let mut by = 1;
            while g.width / (by * 2) >= ENOUGH && g.width % (by * 2) == 0 && g.height % (by * 2) == 0 {
                by *= 2;
            }
            if by > 1 {
                let size = ((g.width / by) as u64) << 32 | (g.height / by) as u64;
                ty.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
                reader.SetCurrentMediaType(VIDEO, None, &ty)?;
            }
        }
        let from = ((options.start_secs * 1e7) as u64).max(*done_us * 10);
        if from > 0 {
            // Lands on the preceding keyframe; the timeline trims the remainder.
            let position = PROPVARIANT::from(from as i64);
            reader.SetCurrentPosition(&GUID::zeroed(), &position)?;
        }

        // Phones film sideways and leave a note about it. The card's converter follows that note
        // by itself, the other one does not.
        let turn = match card {
            Some(_) => 0,
            None => reader.GetNativeMediaType(VIDEO, 0)?.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0),
        };
        let mut upright = Vec::new();
        let mut geometry = Geometry::query(&reader)?;
        // A frame's end is the next frame's start, so frames are delivered one step late.
        let mut held: Option<(IMFSample, u64)> = None;
        loop {
            let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
            reader.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(Error::Video("the decoder failed in the middle of the file".into()));
            }
            let start = (time.max(0) / 10) as u64;
            let ended = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
            if ended || sample.is_some() {
                if let Some((frame, from)) = held.take() {
                    let to = if ended { from + geometry.frame_us } else { start.max(from) };
                    if to > *done_us || *done_us == 0 {
                        if !deliver(&frame, &geometry, turn, &mut upright, from, to, sink)? {
                            return Ok(());
                        }
                        *done_us = to;
                    }
                }
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                geometry = Geometry::query(&reader)?;
            }
            if ended {
                return Ok(());
            }
            if let Some(sample) = sample {
                held = Some((sample, start));
            }
        }
    }
}

/// The picture turned clockwise by 90, 180 or 270 degrees, kept in `out`.
fn turned<'a>(p: &Picture, degrees: u32, out: &'a mut Vec<u8>) -> Picture<'a> {
    let (w, h) = (p.width, p.height);
    let (width, height) = if degrees == 180 { (w, h) } else { (h, w) };
    out.clear();
    out.reserve(w * h * 4);
    for y in 0..height {
        for x in 0..width {
            let (from_x, from_y) = match degrees {
                90 => (y, h - 1 - x),
                180 => (w - 1 - x, h - 1 - y),
                _ => (w - 1 - y, x),
            };
            let row = if p.bottom_up { h - 1 - from_y } else { from_y };
            let at = row * p.stride + from_x * 4;
            out.extend_from_slice(&p.data[at..at + 4]);
        }
    }
    Picture { width, height, stride: width * 4, bottom_up: false, layout: p.layout, data: out }
}

unsafe fn deliver(
    sample: &IMFSample,
    g: &Geometry,
    turn: u32,
    upright: &mut Vec<u8>,
    from: u64,
    to: u64,
    sink: &mut Sink,
) -> Result<bool> {
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
        buffer.Lock(&mut data, None, Some(&mut len))?;
        let bytes = std::slice::from_raw_parts(data, len as usize);
        let result = if bytes.len() < g.stride * g.coded_height {
            Err(Error::Video("the decoder returned a short frame".into()))
        } else {
            // Bottom-up frames store the last row first, so there the lower padding leads.
            let skip = if g.bottom_up { g.coded_height - g.top - g.height } else { g.top };
            let picture = Picture {
                width: g.width,
                height: g.height,
                stride: g.stride,
                bottom_up: g.bottom_up,
                layout: Layout::Bgrx,
                data: &bytes[skip * g.stride + g.left * 4..],
            };
            match turn {
                90 | 180 | 270 => sink(&turned(&picture, turn, upright), from, to),
                _ => sink(&picture, from, to),
            }
        };
        buffer.Unlock()?;
        result
    }
}
