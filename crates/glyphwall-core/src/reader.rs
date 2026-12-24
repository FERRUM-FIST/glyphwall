//! Validating `.gwall` reader over a memory map or a chunked file stream.

use crate::format::*;
use crate::{glyphs, rle};
use memmap2::Mmap;
use miniz_oxide::inflate::core::{decompress, inflate_flags, DecompressorOxide};
use miniz_oxide::inflate::TINFLStatus;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

/// Files up to this size are memory-mapped; larger ones are streamed one frame at a time so their
/// pages never pile up in the working set.
pub const MMAP_LIMIT: u64 = 32 << 20;

enum Source {
    Map { map: Mmap, _file: File },
    Stream { file: File, index: Vec<u8>, buf: Vec<u8> },
}

pub struct Reader {
    header: Header,
    glyphs: Vec<char>,
    total_us: u64,
    source: Source,
    unpacker: Box<DecompressorOxide>,
    /// One frame before its run lengths are expanded; empty for version 1.
    raw: Vec<u8>,
}

impl Reader {
    /// Opens and validates a file, choosing the access strategy by size.
    pub fn open(path: &Path) -> Result<Self> {
        let file = open_shared(path)?;
        let mapped = file.metadata()?.len() <= MMAP_LIMIT;
        Self::from_file(file, mapped)
    }

    /// Opens a file with an explicit strategy: memory-mapped or chunked streaming.
    pub fn open_with(path: &Path, mapped: bool) -> Result<Self> {
        Self::from_file(open_shared(path)?, mapped)
    }

    fn from_file(mut file: File, mapped: bool) -> Result<Self> {
        let file_len = file.metadata()?.len();
        let mut head = [0u8; HEADER_LEN];
        file.read_exact(&mut head).map_err(|e| match e.kind() {
            std::io::ErrorKind::UnexpectedEof => Error::BadMagic,
            _ => Error::Io(e),
        })?;
        let header = Header::parse(&head, file_len)?;

        let mut table = vec![0u8; header.glyph_table_len()];
        file.read_exact(&mut table)?;
        if crc32fast::hash(&table) != header.glyphs_crc {
            return Err(Error::Checksum("glyph table"));
        }
        let glyphs = table
            .chunks_exact(4)
            .map(|b| char::from_u32(u32_at(b, 0)).filter(|c| glyphs::slot(*c).is_some()))
            .collect::<Option<Vec<_>>>()
            .ok_or(Error::Corrupt("glyph table"))?;

        let source = if mapped {
            // SAFETY: the handle is opened without write or delete sharing and is kept alive next to
            // the map, so no other process can modify or truncate the file underneath us.
            let map = unsafe { Mmap::map(&file)? };
            if map.len() as u64 != file_len {
                return Err(Error::Corrupt("file length"));
            }
            Source::Map { map, _file: file }
        } else {
            let mut index = vec![0u8; header.index_len()];
            file.seek(SeekFrom::Start(header.index_offset))?;
            file.read_exact(&mut index)?;
            Source::Stream { file, index, buf: vec![0; header.max_frame_len as usize] }
        };

        let raw = vec![0; header.max_raw_len as usize];
        let mut reader =
            Self { header, glyphs, total_us: 0, source, unpacker: Box::default(), raw };
        reader.total_us = reader.validate_index()?;
        Ok(reader)
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn glyphs(&self) -> &[char] {
        &self.glyphs
    }

    pub fn total_duration_us(&self) -> u64 {
        self.total_us
    }

    pub fn is_mapped(&self) -> bool {
        matches!(self.source, Source::Map { .. })
    }

    fn index(&self) -> &[u8] {
        match &self.source {
            Source::Map { map, .. } => &map[self.header.index_offset as usize..],
            Source::Stream { index, .. } => index,
        }
    }

    /// Index entry of a frame. Panics if `frame` is out of range.
    pub fn entry(&self, frame: u32) -> FrameEntry {
        let at = frame as usize * INDEX_ENTRY_LEN;
        FrameEntry::parse(&self.index()[at..at + INDEX_ENTRY_LEN]).expect("validated on open")
    }

    fn validate_index(&self) -> Result<u64> {
        if crc32fast::hash(self.index()) != self.header.index_crc {
            return Err(Error::Checksum("frame index"));
        }
        let mut expected = (HEADER_LEN + self.header.glyph_table_len()) as u64;
        let mut total = 0u64;
        for (i, raw) in self.index().chunks_exact(INDEX_ENTRY_LEN).enumerate() {
            let e = FrameEntry::parse(raw)?;
            if e.offset != expected || e.len > self.header.max_frame_len || e.duration_us == 0 {
                return Err(Error::Corrupt("frame index"));
            }
            if i == 0 && e.kind != FrameKind::Key {
                return Err(Error::Corrupt("first frame"));
            }
            expected += e.len as u64;
            total += e.duration_us as u64;
        }
        if expected != self.header.index_offset {
            return Err(Error::Corrupt("frame index"));
        }
        Ok(total)
    }

    /// Applies one frame to `planes` (which must hold the preceding frame for a delta) and returns
    /// the range of cells it may have changed. Allocation-free. On error `planes` is unspecified
    /// until the next keyframe has been applied.
    pub fn apply(&mut self, frame: u32, planes: &mut [u8]) -> Result<Range<usize>> {
        let entry = self.entry(frame);
        let n = self.header.cells();
        assert_eq!(planes.len(), n * self.header.color.planes());
        let mut payload: &[u8] = match &mut self.source {
            Source::Map { map, .. } => &map[entry.offset as usize..][..entry.len as usize],
            Source::Stream { file, buf, .. } => {
                let buf = &mut buf[..entry.len as usize];
                file.seek(SeekFrom::Start(entry.offset))?;
                file.read_exact(buf)?;
                buf
            }
        };
        if crc32fast::hash(payload) != entry.crc {
            return Err(Error::Checksum("frame data"));
        }
        if self.header.version != VERSION_PLAIN {
            self.unpacker.init();
            let flags = inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
            let (status, read, written) =
                decompress(&mut self.unpacker, payload, &mut self.raw, 0, flags);
            if status != TINFLStatus::Done || read != payload.len() {
                return Err(Error::Corrupt("frame data"));
            }
            payload = &self.raw[..written];
        }
        if entry.kind == FrameKind::Key {
            planes.fill(0);
        }
        let (mut lo, mut hi) = (usize::MAX, 0);
        for plane in planes.chunks_exact_mut(n) {
            let (len, rest) = payload.split_at_checked(4).ok_or(Error::Corrupt("frame data"))?;
            let (stream, rest) = rest
                .split_at_checked(u32_at(len, 0) as usize)
                .ok_or(Error::Corrupt("frame data"))?;
            payload = rest;
            let dirty = rle::decode_xor(stream, plane)?;
            if !dirty.is_empty() {
                lo = lo.min(dirty.start);
                hi = hi.max(dirty.end);
            }
        }
        if !payload.is_empty() {
            return Err(Error::Corrupt("frame data"));
        }
        if planes[..n].iter().any(|&g| g as usize >= self.glyphs.len()) {
            return Err(Error::Corrupt("glyph index"));
        }
        Ok(match entry.kind {
            FrameKind::Key => 0..n,
            FrameKind::Delta if lo < hi => lo..hi,
            FrameKind::Delta => 0..0,
        })
    }

    /// Decodes every frame once, proving the whole file is sound.
    pub fn verify(&mut self) -> Result<()> {
        let mut planes = vec![0; self.header.cells() * self.header.color.planes()];
        (0..self.header.frame_count).try_for_each(|f| self.apply(f, &mut planes).map(drop))
    }
}

/// Opens for reading while denying writers and deleters, which is what makes mapping sound and
/// keeps cache eviction away from the wallpaper that is currently playing.
fn open_shared(path: &Path) -> Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        options.share_mode(FILE_SHARE_READ);
    }
    Ok(options.open(path)?)
}
