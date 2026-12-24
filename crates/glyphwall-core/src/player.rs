//! Playback clock: turns elapsed time into the minimum decoding and upload work.

use crate::format::*;
use crate::glyphs;
use crate::reader::Reader;
use std::ops::Range;
use std::time::Duration;

/// Consecutive decode failures after which playback stops and holds the last good frame.
const MAX_FAILURES: u32 = 3;

pub struct Player {
    reader: Reader,
    planes: Vec<u8>,
    words: Vec<u32>,
    /// File glyph index to `glyphs::word`.
    slots: [u16; MAX_GLYPHS],
    /// Frame currently held in `planes`, if intact.
    decoded: Option<u32>,
    frame: u32,
    /// Position inside `frame`, in microseconds.
    offset_us: u64,
    failures: u32,
}

impl Player {
    pub fn new(reader: Reader) -> Self {
        let cells = reader.header().cells();
        let mut slots = [0; MAX_GLYPHS];
        for (dst, ch) in slots.iter_mut().zip(reader.glyphs()) {
            *dst = glyphs::word(*ch).expect("validated on open");
        }
        Self {
            planes: vec![0; cells * reader.header().color.planes()],
            words: vec![0; cells],
            slots,
            reader,
            decoded: None,
            frame: 0,
            offset_us: 0,
            failures: 0,
        }
    }

    pub fn header(&self) -> &Header {
        self.reader.header()
    }

    /// GPU-ready cells: atlas slot and glow in the low half, luma or RGB565 in the high half.
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    pub fn frame(&self) -> u32 {
        self.frame
    }

    /// A single-frame file: render once, then sleep.
    pub fn is_static(&self) -> bool {
        self.header().frame_count == 1
    }

    /// Time until the picture next changes; `None` when it never will.
    pub fn until_next(&self) -> Option<Duration> {
        let h = self.header();
        let finished = !h.looping && self.frame + 1 == h.frame_count;
        if self.is_static() || finished || self.failures >= MAX_FAILURES {
            return None;
        }
        let left = self.reader.entry(self.frame).duration_us as u64 - self.offset_us;
        Some(Duration::from_micros(left))
    }

    /// Moves the clock forward and decodes whatever became due. Returns the changed cell range,
    /// which is empty when the visible frame stayed the same. Does not allocate.
    ///
    /// Intermediate frames are applied but never presented, so an FPS cap below the clip's own rate
    /// costs a few extra microseconds of RLE rather than extra GPU work.
    pub fn advance(&mut self, elapsed: Duration) -> Result<Range<usize>> {
        if self.failures >= MAX_FAILURES {
            return Ok(0..0);
        }
        let mut left = elapsed.as_micros() as u64;
        if self.header().looping {
            left %= self.reader.total_duration_us();
        }
        self.offset_us += left;
        loop {
            let duration = self.reader.entry(self.frame).duration_us as u64;
            if self.offset_us < duration {
                break;
            }
            if self.frame + 1 < self.header().frame_count {
                self.frame += 1;
            } else if self.header().looping {
                self.frame = 0;
            } else {
                self.offset_us = 0;
                break;
            }
            self.offset_us -= duration;
        }
        self.decode_current()
    }

    fn decode_current(&mut self) -> Result<Range<usize>> {
        if self.decoded == Some(self.frame) {
            return Ok(0..0);
        }
        // Walk back to the nearest keyframe, or to the frame we already have.
        let mut first = self.frame;
        while self.reader.entry(first).kind != FrameKind::Key {
            if self.decoded.is_some_and(|d| d + 1 == first) {
                break;
            }
            first -= 1;
        }
        self.decoded = None;
        let (mut lo, mut hi) = (usize::MAX, 0);
        for frame in first..=self.frame {
            match self.reader.apply(frame, &mut self.planes) {
                Ok(dirty) if dirty.is_empty() => {}
                Ok(dirty) => {
                    lo = lo.min(dirty.start);
                    hi = hi.max(dirty.end);
                }
                Err(e) => {
                    self.failures += 1;
                    return Err(e);
                }
            }
        }
        self.decoded = Some(self.frame);
        self.failures = 0;
        if lo >= hi {
            return Ok(0..0);
        }
        self.build_words(lo..hi);
        Ok(lo..hi)
    }

    fn build_words(&mut self, range: Range<usize>) {
        let n = self.words.len();
        let planes = self.header().color.planes();
        for i in range {
            let mut value = 0u32;
            if planes > 1 {
                value = self.planes[n + i] as u32;
            }
            if planes > 2 {
                value |= (self.planes[2 * n + i] as u32) << 8;
            }
            self.words[i] = self.slots[self.planes[i] as usize] as u32 | value << 16;
        }
    }
}
