//! A looping video, silent unless asked otherwise, decoded by the media engine into a texture of ours.

use crate::{Span, Stage};
use glyphwall_core::config::Tune;
use std::path::Path;
use windows::core::{Interface, Result, BSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoEvent {
    /// The first picture can be taken.
    Ready,
    Failed,
}

#[windows_core::implement(IMFMediaEngineNotify)]
struct Notify(Box<dyn Fn(VideoEvent) + Send + Sync>);

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> Result<()> {
        match MF_MEDIA_ENGINE_EVENT(event as i32) {
            MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY => (self.0)(VideoEvent::Ready),
            MF_MEDIA_ENGINE_EVENT_ERROR => (self.0)(VideoEvent::Failed),
            _ => {}
        }
        Ok(())
    }
}

pub struct Video {
    engine: IMFMediaEngineEx,
    _manager: IMFDXGIDeviceManager,
    /// The time stamp of the frame last taken.
    taken: i64,
    span: Span,
}

impl Video {
    /// Starts decoding on the stage's graphics device. `tell` is called from a thread of Windows'
    /// choosing.
    pub fn new(
        stage: &Stage,
        path: &Path,
        tune: Tune,
        span: Span,
        tell: impl Fn(VideoEvent) + Send + Sync + 'static,
    ) -> Result<Self> {
        // SAFETY: standard media engine setup; every object outlives the calls that use it.
        unsafe {
            // A window thread has chosen its own kind already, which serves as well.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.expect("set on success");
            manager.ResetDevice(&stage.device, token)?;

            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 3)?;
            let attributes = attributes.expect("set on success");
            let notify: IMFMediaEngineNotify = Notify(Box::new(tell)).into();
            attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
            attributes.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;

            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            // A silent one is told before it starts, so that no sound is decoded at all.
            let flags = if tune.volume == 0 { MF_MEDIA_ENGINE_FORCEMUTE.0 as u32 } else { 0 };
            let engine: IMFMediaEngineEx = factory.CreateInstance(flags, &attributes)?.cast()?;
            engine.SetMuted(tune.volume == 0)?;
            engine.SetVolume(f64::from(tune.volume) / 100.0)?;
            let rate = f64::from(tune.speed) / 100.0;
            engine.SetDefaultPlaybackRate(rate)?;
            engine.SetPlaybackRate(rate)?;
            engine.SetLoop(true)?;
            engine.SetAutoPlay(true)?;
            engine.SetSource(&BSTR::from(path.as_os_str().to_string_lossy().as_ref()))?;
            Ok(Self { engine, _manager: manager, taken: i64::MIN, span })
        }
    }

    /// Puts a newly due frame, cropped to cover the screen, into the stage's photo. False when the
    /// frame there is still the right one.
    pub fn frame(&mut self, stage: &mut Stage) -> Result<bool> {
        // SAFETY: the outputs and rectangles live for the duration of the calls.
        unsafe {
            let Ok(stamp) = self.engine.OnVideoStreamTick() else { return Ok(false) };
            let (mut w, mut h) = (0, 0);
            if stamp == self.taken || self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h)).is_err() {
                return Ok(false);
            }
            if w == 0 || h == 0 {
                return Ok(false);
            }
            let room = stage.size();
            let (x, y, cw, ch) = self.span.part((w, h), room);
            let size = (cw.min(room.0), ch.min(room.1));
            let part = MFVideoNormalizedRect {
                left: x as f32 / w as f32,
                top: y as f32 / h as f32,
                right: (x + cw) as f32 / w as f32,
                bottom: (y + ch) as f32 / h as f32,
            };
            let all = RECT { left: 0, top: 0, right: size.0 as i32, bottom: size.1 as i32 };
            let target = stage.photo_texture(size)?;
            self.engine.TransferVideoFrame(&target, Some(&part), &all, None)?;
            self.taken = stamp;
            Ok(true)
        }
    }

    pub fn play(&self, on: bool) {
        // SAFETY: simple calls; failure only means there is nothing to play yet.
        let _ = unsafe {
            if on {
                self.engine.Play()
            } else {
                self.engine.Pause()
            }
        };
    }

    /// Seconds into the video.
    pub fn position(&self) -> f64 {
        // SAFETY: a plain getter.
        unsafe { self.engine.GetCurrentTime() }
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        // SAFETY: stops its threads.
        let _ = unsafe { self.engine.Shutdown() };
    }
}
