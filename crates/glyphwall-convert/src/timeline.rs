//! Resamples variable-rate input onto the target frame rate.

use crate::cells::{Picture, Quantizer};
use crate::{Error, Options, Result};
use glyphwall_core::format::Header;
use glyphwall_core::writer::{Cell, Writer};

/// Longest single frame; also what a still image gets.
const MAX_FRAME_US: u64 = 60_000_000;

pub struct Timeline {
    writer: Writer,
    quantizer: Quantizer,
    fps: u64,
    start_us: u64,
    end_us: u64,
    /// Cells waiting for their end time, and the tick at which they appear.
    pending: Vec<Cell>,
    pending_tick: Option<u64>,
    /// End of the most recent source frame, relative to the start of the section.
    tail_us: u64,
}

impl Timeline {
    pub fn new(writer: Writer, quantizer: Quantizer, options: &Options) -> Self {
        let us = |s: f64| (s * 1e6) as u64;
        let start_us = us(options.start_secs);
        Self {
            writer,
            quantizer,
            fps: options.fps as u64,
            start_us,
            end_us: options.max_secs.map_or(u64::MAX, |s| start_us.saturating_add(us(s))),
            pending: Vec::new(),
            pending_tick: None,
            tail_us: 0,
        }
    }

    /// First output tick at or after a moment.
    fn tick(&self, us: u64) -> u64 {
        (us * self.fps).div_ceil(1_000_000)
    }

    /// Adds a source frame shown during `start_us..end_us`; returns false once enough was seen.
    pub fn push(&mut self, picture: &Picture, start_us: u64, end_us: u64) -> Result<bool> {
        if start_us >= self.end_us {
            return Ok(false);
        }
        let end_us = end_us.min(self.end_us);
        if end_us <= self.start_us {
            return Ok(true);
        }
        let start = start_us.saturating_sub(self.start_us);
        self.tail_us = end_us - self.start_us;
        let tick = self.tick(start);
        // Gone again before the next tick, as every other frame of a 60 FPS video is at 30.
        if self.pending_tick.is_some() && self.tick(self.tail_us) <= tick {
            return Ok(end_us < self.end_us);
        }
        self.flush(tick)?;
        self.quantizer.convert(picture);
        self.pending.clear();
        self.pending.extend_from_slice(self.quantizer.cells());
        self.pending_tick = Some(self.pending_tick.map_or(tick, |t| t.max(tick)));
        Ok(end_us < self.end_us)
    }

    /// Writes the pending frame if it is visible for at least one tick before `until`.
    fn flush(&mut self, until: u64) -> Result<()> {
        let Some(from) = self.pending_tick else { return Ok(()) };
        if until <= from {
            return Ok(());
        }
        // Derive durations from absolute times so rounding never accumulates.
        let at = |tick: u64| tick * 1_000_000 / self.fps;
        let mut left = at(until) - at(from);
        while left > 0 {
            let part = left.min(MAX_FRAME_US);
            self.writer.push(&self.pending, part as u32)?;
            left -= part;
        }
        self.pending_tick = Some(until);
        Ok(())
    }

    pub fn finish(mut self) -> Result<Header> {
        let Some(from) = self.pending_tick else {
            return Err(Error::Options("the selected section contains no frames".into()));
        };
        let end = self.tick(self.tail_us);
        // A clip shorter than one tick still deserves its one frame.
        self.flush(if self.writer.frame_count() == 0 { end.max(from + 1) } else { end })?;
        Ok(self.writer.finish()?)
    }
}
