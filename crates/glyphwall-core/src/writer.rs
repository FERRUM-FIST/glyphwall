//! Streaming `.gwall` encoder. Holds two frames' worth of planes, never the whole clip.

use crate::format::*;
use crate::{glyphs, rle};
use miniz_oxide::deflate::core::{compress, CompressorOxide, TDEFLFlush, TDEFLStatus};
use miniz_oxide::DataFormat;
use std::fs::{self, File};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// One grid cell. `value` is ignored for mono, luma (0..=255) for tinted, RGB565 for full colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    /// Index into the file's own glyph table.
    pub glyph: u8,
    pub value: u16,
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub cols: u16,
    pub rows: u16,
    pub cell_w: u16,
    pub cell_h: u16,
    pub color: ColorMode,
    pub tint: u32,
    pub background: u32,
    /// 0..=1, see [`Header::glow`].
    pub glow: f32,
    pub looping: bool,
    pub keyframe_interval: u16,
    /// Glyph table; entry 0 should be the blank so empty areas compress to nothing.
    pub glyphs: Vec<char>,
}

/// Writes to a sibling temporary file and renames it into place in [`Writer::finish`], so readers
/// never observe a half-written wallpaper and an interrupted bake leaves nothing behind.
pub struct Writer {
    out: Option<BufWriter<File>>,
    temp: PathBuf,
    dest: PathBuf,
    header: Header,
    index: Vec<FrameEntry>,
    offset: u64,
    since_key: u16,
    prev: Vec<u8>,
    cur: Vec<u8>,
    key_buf: Vec<u8>,
    delta_buf: Vec<u8>,
    packer: Box<CompressorOxide>,
    packed: Vec<u8>,
}

impl Writer {
    pub fn create(dest: &Path, spec: Spec) -> Result<Self> {
        Self::create_as(dest, spec, VERSION)
    }

    /// Writes files the way the first release did, to prove that they stay readable.
    #[doc(hidden)]
    pub fn create_version_1(dest: &Path, spec: Spec) -> Result<Self> {
        Self::create_as(dest, spec, VERSION_PLAIN)
    }

    fn create_as(dest: &Path, spec: Spec, version: u16) -> Result<Self> {
        let header = Header {
            version,
            looping: spec.looping,
            color: spec.color,
            cols: spec.cols,
            rows: spec.rows,
            cell_w: spec.cell_w,
            cell_h: spec.cell_h,
            frame_count: 0,
            glyph_count: u16::try_from(spec.glyphs.len()).unwrap_or(u16::MAX),
            keyframe_interval: spec.keyframe_interval.max(1),
            tint: spec.tint & 0xff_ffff,
            background: spec.background & 0xff_ffff,
            glow: spec.glow,
            index_offset: 0,
            max_frame_len: 0,
            max_raw_len: 0,
            glyphs_crc: 0,
            index_crc: 0,
        };
        header.check_geometry()?;
        if let Some(bad) = spec.glyphs.iter().find(|c| glyphs::slot(**c).is_none()) {
            return Err(Error::Invalid(format!("glyph {bad:?} is not in the GlyphWall atlas")));
        }
        let table: Vec<u8> = spec.glyphs.iter().flat_map(|c| (*c as u32).to_le_bytes()).collect();

        let mut name = dest.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{}.tmp", std::process::id()));
        let temp = dest.with_file_name(name);
        let mut out = BufWriter::new(File::create(&temp).map_err(|e| {
            std::io::Error::new(e.kind(), format!("could not create {}: {e}", temp.display()))
        })?);
        out.write_all(&[0; HEADER_LEN])?;
        out.write_all(&table)?;

        let plane_bytes = header.cells() * header.color.planes();
        Ok(Self {
            out: Some(out),
            temp,
            dest: dest.to_path_buf(),
            offset: (HEADER_LEN + table.len()) as u64,
            header: Header { glyphs_crc: crc32fast::hash(&table), ..header },
            index: Vec::new(),
            since_key: 0,
            prev: vec![0; plane_bytes],
            cur: vec![0; plane_bytes],
            key_buf: Vec::new(),
            delta_buf: Vec::new(),
            packer: Box::default(),
            packed: Vec::new(),
        })
    }

    pub fn frame_count(&self) -> usize {
        self.index.len()
    }

    /// Appends a frame. A frame identical to the previous one only extends its duration.
    pub fn push(&mut self, cells: &[Cell], duration_us: u32) -> Result<()> {
        let n = self.header.cells();
        if cells.len() != n {
            return Err(Error::Invalid(format!("expected {n} cells, got {}", cells.len())));
        }
        if duration_us == 0 {
            return Err(Error::Invalid("frame duration must not be zero".into()));
        }
        let (glyph_plane, rest) = self.cur.split_at_mut(n);
        for (dst, cell) in glyph_plane.iter_mut().zip(cells) {
            if cell.glyph as u16 >= self.header.glyph_count {
                return Err(Error::Invalid(format!("glyph index {} out of range", cell.glyph)));
            }
            *dst = cell.glyph;
        }
        for (plane, shift) in rest.chunks_exact_mut(n).zip([0, 8]) {
            for (dst, cell) in plane.iter_mut().zip(cells) {
                *dst = (cell.value >> shift) as u8;
            }
        }

        if self.cur == self.prev {
            if let Some(last) = self.index.last_mut() {
                if let Some(total) = last.duration_us.checked_add(duration_us) {
                    last.duration_us = total;
                    return Ok(());
                }
            }
        }
        if self.index.len() as u32 >= MAX_FRAMES {
            return Err(Error::Invalid("too many frames".into()));
        }

        encode_planes(&self.cur, None, n, &mut self.key_buf);
        let mut kind = FrameKind::Key;
        if !self.index.is_empty() && self.since_key + 1 < self.header.keyframe_interval {
            encode_planes(&self.cur, Some(&self.prev), n, &mut self.delta_buf);
            if self.delta_buf.len() < self.key_buf.len() {
                kind = FrameKind::Delta;
            }
        }
        let mut payload = match kind {
            FrameKind::Key => &self.key_buf,
            FrameKind::Delta => &self.delta_buf,
        };
        if self.header.version != VERSION_PLAIN {
            self.header.max_raw_len = self.header.max_raw_len.max(payload.len() as u32);
            pack(&mut self.packer, payload, &mut self.packed)?;
            payload = &self.packed;
        }
        self.since_key = if kind == FrameKind::Key { 0 } else { self.since_key + 1 };
        self.out.as_mut().expect("open until finish").write_all(payload)?;
        let len = payload.len() as u32;
        self.index.push(FrameEntry {
            offset: self.offset,
            len,
            crc: crc32fast::hash(payload),
            duration_us,
            kind,
        });
        self.offset += len as u64;
        self.header.max_frame_len = self.header.max_frame_len.max(len);
        std::mem::swap(&mut self.cur, &mut self.prev);
        Ok(())
    }

    /// Writes the index and final header, then atomically moves the file into place.
    pub fn finish(mut self) -> Result<Header> {
        if self.index.is_empty() {
            return Err(Error::Invalid("no frames were written".into()));
        }
        let index: Vec<u8> = self.index.iter().flat_map(FrameEntry::to_bytes).collect();
        self.header.frame_count = self.index.len() as u32;
        self.header.index_offset = self.offset;
        self.header.index_crc = crc32fast::hash(&index);
        let mut out = self.out.take().expect("finish runs once");
        out.write_all(&index)?;
        out.seek(SeekFrom::Start(0))?;
        out.write_all(&self.header.to_bytes())?;
        out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        fs::rename(&self.temp, &self.dest).map_err(|e| {
            let why = format!("could not replace {} (is it in use?): {e}", self.dest.display());
            std::io::Error::new(e.kind(), why)
        })?;
        Ok(self.header.clone())
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.out = None;
        // After a successful finish the temporary name no longer exists, so this is a no-op.
        let _ = fs::remove_file(&self.temp);
    }
}

/// Raw DEFLATE at the strongest setting; it runs once, reading back is equally quick at any level.
fn pack(packer: &mut CompressorOxide, data: &[u8], out: &mut Vec<u8>) -> Result<()> {
    packer.set_format_and_level(DataFormat::Raw, 9);
    packer.reset();
    out.resize(data.len() + data.len() / 1000 + 64, 0);
    let (status, _, written) = compress(packer, data, out, TDEFLFlush::Finish);
    if status != TDEFLStatus::Done {
        return Err(Error::Invalid(format!("compression failed: {status:?}")));
    }
    out.truncate(written);
    Ok(())
}

fn encode_planes(cur: &[u8], prev: Option<&[u8]>, n: usize, out: &mut Vec<u8>) {
    out.clear();
    for (i, plane) in cur.chunks_exact(n).enumerate() {
        let at = out.len();
        out.extend([0; 4]);
        rle::encode(plane, prev.map(|p| &p[i * n..(i + 1) * n]), out);
        let len = (out.len() - at - 4) as u32;
        out[at..at + 4].copy_from_slice(&len.to_le_bytes());
    }
}
