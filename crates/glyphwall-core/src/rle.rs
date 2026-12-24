//! Byte-oriented XOR run-length coding.
//!
//! Every plane of every frame is stored as `current XOR reference`. For delta frames the reference
//! is the previous frame, for keyframes it is an all-zero grid, so one decoder handles both and
//! applies the stream **in place**: no scratch buffer and no allocation during playback.
//!
//! Control byte: the top two bits are the opcode, the low six the length minus one. A length field
//! of 63 means "64 plus a LEB128 varint that follows".

use crate::format::{Error, Result};
use std::ops::Range;

const OP_LITERAL: u8 = 0 << 6;
const OP_RUN: u8 = 1 << 6;
const OP_SKIP: u8 = 2 << 6;

fn put_op(out: &mut Vec<u8>, op: u8, len: usize) {
    debug_assert!(len > 0);
    if len < 64 {
        out.push(op | (len - 1) as u8);
        return;
    }
    out.push(op | 63);
    let mut rest = len - 64;
    while rest >= 0x80 {
        out.push(rest as u8 | 0x80);
        rest >>= 7;
    }
    out.push(rest as u8);
}

/// Appends the encoding of `cur ^ reference` to `out`. `None` means an all-zero reference.
pub fn encode(cur: &[u8], reference: Option<&[u8]>, out: &mut Vec<u8>) {
    if let Some(r) = reference {
        assert_eq!(r.len(), cur.len(), "planes must have equal length");
    }
    let at = |i: usize| cur[i] ^ reference.map_or(0, |r| r[i]);
    let flush = |out: &mut Vec<u8>, range: Range<usize>| {
        if !range.is_empty() {
            put_op(out, OP_LITERAL, range.len());
            out.extend(range.map(at));
        }
    };

    let (mut i, mut literal_start) = (0, 0);
    while i < cur.len() {
        let value = at(i);
        let mut end = i + 1;
        while end < cur.len() && at(end) == value {
            end += 1;
        }
        let run = end - i;
        // Breaking a literal costs an extra control byte, so short runs stay inside it.
        if run >= 3 || (value == 0 && run == 2) {
            flush(out, literal_start..i);
            if value == 0 {
                put_op(out, OP_SKIP, run);
            } else {
                put_op(out, OP_RUN, run);
                out.push(value);
            }
            literal_start = end;
        }
        i = end;
    }
    flush(out, literal_start..cur.len());
}

/// XORs an encoded stream into `dst`, returning the smallest range that may have changed.
///
/// The stream must describe exactly `dst.len()` bytes and be consumed completely; anything else is
/// reported as corruption. `dst` may be partially modified on error.
pub fn decode_xor(mut src: &[u8], dst: &mut [u8]) -> Result<Range<usize>> {
    const BAD: Error = Error::Corrupt("RLE stream");
    let mut pos = 0usize;
    let (mut lo, mut hi) = (usize::MAX, 0usize);

    while let Some((&control, rest)) = src.split_first() {
        src = rest;
        let mut len = (control & 63) as usize + 1;
        if len == 64 {
            let mut shift = 0;
            loop {
                let (&byte, rest) = src.split_first().ok_or(BAD)?;
                src = rest;
                if shift > 21 {
                    return Err(BAD);
                }
                len += ((byte & 0x7f) as usize) << shift;
                shift += 7;
                if byte & 0x80 == 0 {
                    break;
                }
            }
        }
        let end = pos + len;
        let target = dst.get_mut(pos..end).ok_or(BAD)?;
        match control & 0xc0 {
            OP_LITERAL => {
                let (data, rest) = src.split_at_checked(len).ok_or(BAD)?;
                src = rest;
                for (d, s) in target.iter_mut().zip(data) {
                    *d ^= s;
                }
            }
            OP_RUN => {
                let (&value, rest) = src.split_first().ok_or(BAD)?;
                src = rest;
                for d in target {
                    *d ^= value;
                }
            }
            OP_SKIP => {
                pos = end;
                continue;
            }
            _ => return Err(BAD),
        }
        lo = lo.min(pos);
        hi = end;
        pos = end;
    }
    if pos != dst.len() {
        return Err(BAD);
    }
    Ok(if lo == usize::MAX { 0..0 } else { lo..hi })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(cur: &[u8], prev: Option<&[u8]>) -> (usize, Range<usize>) {
        let mut out = Vec::new();
        encode(cur, prev, &mut out);
        let mut dst = prev.map_or(vec![0; cur.len()], <[u8]>::to_vec);
        let dirty = decode_xor(&out, &mut dst).unwrap();
        assert_eq!(dst, cur);
        (out.len(), dirty)
    }

    #[test]
    fn round_trips_edge_shapes() {
        round_trip(&[], None);
        round_trip(&[7], None);
        round_trip(&[0, 0], None);
        for n in [62, 63, 64, 65, 127, 128, 191, 192, 20_000] {
            round_trip(&vec![9; n], None);
            round_trip(&vec![0; n], None);
            round_trip(&(0..n).map(|i| (i * 7 + i / 5) as u8).collect::<Vec<_>>(), None);
        }
    }

    #[test]
    fn round_trips_pseudo_random_deltas() {
        let mut state = 0x1234_5678u32;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        for density in [2, 5, 50] {
            let prev: Vec<u8> = (0..5000).map(|_| next() as u8 % 6).collect();
            let cur: Vec<u8> =
                prev.iter().map(|&p| if next() % density == 0 { next() as u8 } else { p }).collect();
            round_trip(&cur, Some(&prev));
        }
    }

    #[test]
    fn unchanged_plane_is_tiny_and_clean() {
        let plane = vec![3u8; 16_000];
        let (len, dirty) = round_trip(&plane, Some(&plane));
        assert!(len <= 4, "got {len}");
        assert!(dirty.is_empty());
    }

    #[test]
    fn dirty_range_is_tight() {
        let prev = vec![1u8; 100];
        let mut cur = prev.clone();
        cur[40] = 2;
        cur[59] = 9;
        assert_eq!(round_trip(&cur, Some(&prev)).1, 40..60);
    }

    #[test]
    fn rejects_malformed_streams() {
        let mut dst = [0u8; 8];
        assert!(decode_xor(&[], &mut dst).is_err(), "too short");
        assert!(decode_xor(&[OP_SKIP | 20], &mut dst).is_err(), "overrun");
        assert!(decode_xor(&[OP_LITERAL | 7, 1, 2], &mut dst).is_err(), "truncated literal");
        assert!(decode_xor(&[OP_RUN | 7], &mut dst).is_err(), "run without value");
        assert!(decode_xor(&[0xc0], &mut dst).is_err(), "unknown opcode");
        assert!(decode_xor(&[OP_SKIP | 63, 0xff, 0xff, 0xff, 0xff, 0xff, 1], &mut dst).is_err());
        assert!(decode_xor(&[OP_SKIP | 7, OP_SKIP], &mut dst).is_err(), "trailing op");
    }
}
