//! End-to-end tests of the `.gwall` codec: writer, both reader strategies and the playback clock.

use glyphwall_core::format::{ColorMode, Error, FrameKind, HEADER_LEN};
use glyphwall_core::writer::{Cell, Spec, Writer};
use glyphwall_core::{glyphs, Player, Reader};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell as StdCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const COLS: u16 = 24;
const ROWS: u16 = 10;
const N: usize = COLS as usize * ROWS as usize;
const FRAME_US: u32 = 100_000;
const FRAME: Duration = Duration::from_micros(FRAME_US as u64);

thread_local!(static ALLOCATIONS: StdCell<usize> = const { StdCell::new(0) });

struct Counting;
// SAFETY: forwards verbatim to the system allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn spec(color: ColorMode) -> Spec {
    Spec {
        cols: COLS,
        rows: ROWS,
        cell_w: 8,
        cell_h: 16,
        color,
        tint: 0x00ff41,
        background: 0,
        glow: 0.5,
        looping: true,
        keyframe_interval: 5,
        glyphs: " .:-=+*#%@".chars().collect(),
    }
}

/// A bright bar sweeping over a gradient: some cells change each frame, most do not.
fn frame(i: usize) -> Vec<Cell> {
    (0..N)
        .map(|c| {
            let lit = c % COLS as usize == i % COLS as usize;
            Cell { glyph: if lit { 9 } else { (c / 40) as u8 }, value: (c * 257 + lit as usize * 99) as u16 }
        })
        .collect()
}

fn write(path: &Path, spec: Spec, frames: impl IntoIterator<Item = Vec<Cell>>) {
    let mut w = Writer::create(path, spec).unwrap();
    for f in frames {
        w.push(&f, FRAME_US).unwrap();
    }
    w.finish().unwrap();
}

fn sample(color: ColorMode, frames: usize) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clip.gwall");
    write(&path, spec(color), (0..frames).map(frame));
    (dir, path)
}

fn expected_words(i: usize, color: ColorMode) -> Vec<u32> {
    let table: Vec<char> = spec(color).glyphs;
    frame(i)
        .iter()
        .map(|c| {
            let value = match color {
                ColorMode::Mono => 0,
                ColorMode::Tinted => c.value & 0xff,
                ColorMode::Full => c.value,
            };
            glyphs::word(table[c.glyph as usize]).unwrap() as u32 | (value as u32) << 16
        })
        .collect()
}

#[test]
fn plays_back_exactly_in_every_mode_and_strategy() {
    for color in [ColorMode::Mono, ColorMode::Tinted, ColorMode::Full] {
        let (_dir, path) = sample(color, 13);
        for mapped in [true, false] {
            let reader = Reader::open_with(&path, mapped).unwrap();
            assert_eq!(reader.is_mapped(), mapped);
            let mut player = Player::new(reader);
            player.advance(Duration::ZERO).unwrap();
            // Two and a bit loops, crossing the wrap-around.
            for step in 0..30 {
                assert_eq!(player.frame() as usize, step % 13);
                assert_eq!(player.words(), expected_words(step % 13, color), "{color:?} {step}");
                assert_eq!(player.until_next(), Some(FRAME));
                player.advance(FRAME).unwrap();
            }
        }
    }
}

#[test]
fn files_from_before_compression_still_play() {
    for color in [ColorMode::Mono, ColorMode::Full] {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("old.gwall"), dir.path().join("new.gwall"));
        let mut w = Writer::create_version_1(&old, spec(color)).unwrap();
        (0..13).for_each(|i| w.push(&frame(i), FRAME_US).unwrap());
        w.finish().unwrap();
        write(&new, spec(color), (0..13).map(frame));
        assert_eq!(fs::read(&old).unwrap()[4], 1);
        for mapped in [true, false] {
            let mut player = Player::new(Reader::open_with(&old, mapped).unwrap());
            player.advance(Duration::ZERO).unwrap();
            for step in 0..30 {
                assert_eq!(player.words(), expected_words(step % 13, color));
                player.advance(FRAME).unwrap();
            }
            // Full colour looks best with a glow; files that never heard of it get the usual one.
            assert_eq!(player.header().glow > 0.0, color == ColorMode::Full);
        }
        assert!(fs::metadata(&new).unwrap().len() < fs::metadata(&old).unwrap().len());
    }
}

#[test]
fn skipping_frames_lands_on_the_same_picture() {
    let (_dir, path) = sample(ColorMode::Full, 23);
    for stride in [2u32, 3, 7, 11, 22, 23, 24, 1000] {
        let mut player = Player::new(Reader::open(&path).unwrap());
        player.advance(Duration::ZERO).unwrap();
        for i in 1..12 {
            player.advance(FRAME * stride).unwrap();
            let want = (i * stride as usize) % 23;
            assert_eq!(player.frame() as usize, want);
            assert_eq!(player.words(), expected_words(want, ColorMode::Full));
        }
    }
}

#[test]
fn dirty_ranges_cover_every_change() {
    let (_dir, path) = sample(ColorMode::Full, 13);
    let mut player = Player::new(Reader::open(&path).unwrap());
    assert_eq!(player.advance(Duration::ZERO).unwrap(), 0..N);
    let mut shadow = player.words().to_vec();
    for _ in 0..40 {
        let dirty = player.advance(FRAME).unwrap();
        shadow[dirty.clone()].copy_from_slice(&player.words()[dirty]);
        assert_eq!(shadow, player.words());
    }
    assert!(player.advance(Duration::from_micros(10)).unwrap().is_empty());
}

#[test]
fn playback_does_not_allocate() {
    for mapped in [true, false] {
        let (_dir, path) = sample(ColorMode::Full, 23);
        let mut player = Player::new(Reader::open_with(&path, mapped).unwrap());
        player.advance(Duration::ZERO).unwrap();
        let before = ALLOCATIONS.with(StdCell::get);
        for _ in 0..200 {
            player.advance(FRAME).unwrap();
        }
        assert_eq!(ALLOCATIONS.with(StdCell::get) - before, 0, "mapped={mapped}");
    }
}

#[test]
fn identical_frames_collapse_into_a_static_wallpaper() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.gwall");
    write(&path, spec(ColorMode::Tinted), std::iter::repeat_n(frame(0), 50));
    let reader = Reader::open(&path).unwrap();
    assert_eq!(reader.header().frame_count, 1);
    assert_eq!(reader.total_duration_us(), 50 * FRAME_US as u64);
    let mut player = Player::new(reader);
    assert!(!player.advance(Duration::ZERO).unwrap().is_empty());
    assert!(player.is_static());
    assert_eq!(player.until_next(), None, "nothing left to wake up for");
    assert!(player.advance(Duration::from_secs(3600)).unwrap().is_empty());
}

#[test]
fn non_looping_clips_stop_on_the_last_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("once.gwall");
    write(&path, Spec { looping: false, ..spec(ColorMode::Full) }, (0..4).map(frame));
    let mut player = Player::new(Reader::open(&path).unwrap());
    player.advance(Duration::from_secs(60)).unwrap();
    assert_eq!(player.frame(), 3);
    assert_eq!(player.until_next(), None);
}

#[test]
fn deltas_and_keyframes_are_both_used_and_pay_off() {
    let (_dir, path) = sample(ColorMode::Full, 20);
    let reader = Reader::open(&path).unwrap();
    let kinds: Vec<_> = (0..20).map(|i| reader.entry(i)).collect();
    let keys = kinds.iter().filter(|e| e.kind == FrameKind::Key).count();
    assert_eq!(keys, 4, "one keyframe per interval of five");
    assert!(kinds[1].len * 2 < kinds[0].len, "delta {} vs key {}", kinds[1].len, kinds[0].len);
}

#[test]
fn any_single_corrupt_byte_is_detected() {
    let (dir, path) = sample(ColorMode::Full, 7);
    let good = fs::read(&path).unwrap();
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    std::thread::scope(|scope| {
        for worker in 0..workers {
            let (good, dir) = (&good, dir.path());
            scope.spawn(move || {
                let bad_path = dir.join(format!("bad{worker}.gwall"));
                for at in (worker..good.len()).step_by(workers) {
                    let mut bad = good.clone();
                    bad[at] ^= 0x40;
                    fs::write(&bad_path, &bad).unwrap();
                    for mapped in [true, false] {
                        let result = Reader::open_with(&bad_path, mapped).and_then(|mut r| r.verify());
                        assert!(result.is_err(), "byte {at} mapped={mapped}");
                    }
                }
            });
        }
    });
}

#[test]
fn truncated_and_foreign_files_are_rejected() {
    let (dir, path) = sample(ColorMode::Mono, 7);
    let good = fs::read(&path).unwrap();
    let bad_path = dir.path().join("bad.gwall");
    for len in [0, 3, HEADER_LEN - 1, HEADER_LEN, HEADER_LEN + 5, good.len() / 2, good.len() - 1] {
        fs::write(&bad_path, &good[..len]).unwrap();
        assert!(Reader::open(&bad_path).is_err(), "length {len}");
    }
    fs::write(&bad_path, vec![0x89; 500]).unwrap();
    assert!(matches!(Reader::open(&bad_path), Err(Error::BadMagic)));
}

#[test]
fn playback_survives_a_damaged_frame_and_recovers_at_the_next_keyframe() {
    let (dir, path) = sample(ColorMode::Full, 20);
    let entry = Reader::open(&path).unwrap().entry(2);
    let mut bytes = fs::read(&path).unwrap();
    bytes[entry.offset as usize + 6] ^= 0xff;
    let bad_path = dir.path().join("bad.gwall");
    fs::write(&bad_path, bytes).unwrap();

    let mut player = Player::new(Reader::open(&bad_path).unwrap());
    player.advance(Duration::ZERO).unwrap();
    player.advance(FRAME).unwrap();
    let last_good = player.words().to_vec();
    assert!(player.advance(FRAME).is_err());
    assert_eq!(player.words(), last_good, "keeps showing the last good frame");
    player.advance(FRAME * 3).unwrap();
    assert_eq!(player.words(), expected_words(5, ColorMode::Full));
}

#[test]
fn writer_validates_input_and_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.gwall");
    let bad_glyph = Spec { glyphs: vec![' ', 'é'], ..spec(ColorMode::Mono) };
    assert!(Writer::create(&path, bad_glyph).is_err());
    assert!(Writer::create(&path, Spec { cols: 0, ..spec(ColorMode::Mono) }).is_err());

    let mut w = Writer::create(&path, spec(ColorMode::Mono)).unwrap();
    assert!(w.push(&frame(0)[1..], FRAME_US).is_err());
    assert!(w.push(&[Cell { glyph: 10, value: 0 }; N], FRAME_US).is_err());
    assert!(w.push(&frame(0), 0).is_err());
    assert!(w.finish().is_err(), "no frames");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0, "no temporary files left behind");
}

#[cfg(windows)]
#[test]
fn an_open_wallpaper_cannot_be_modified_or_deleted() {
    let (_dir, path) = sample(ColorMode::Mono, 3);
    let reader = Reader::open(&path).unwrap();
    assert!(fs::write(&path, b"boom").is_err());
    assert!(fs::remove_file(&path).is_err());
    drop(reader);
    fs::remove_file(&path).unwrap();
}
