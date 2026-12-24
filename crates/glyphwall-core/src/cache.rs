//! Size-capped LRU cache of baked wallpapers.
//!
//! The directory itself is the database: an entry's modification time is its last use, so there is
//! no index file to corrupt and concurrent converters cannot disagree about state.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Temporary files older than this belong to a converter that died.
const STALE_TEMP: Duration = Duration::from_secs(24 * 3600);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub bytes: u64,
    pub last_used: SystemTime,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Evicted {
    pub files: usize,
    pub bytes: u64,
}

pub struct Cache {
    dir: PathBuf,
    max_bytes: u64,
}

impl Cache {
    pub fn open(dir: impl Into<PathBuf>, max_bytes: u64) -> io::Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        Ok(Self { dir, max_bytes })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path_for(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.gwall"))
    }

    /// Looks an entry up and marks it as most recently used.
    pub fn get(&self, key: &str) -> Option<PathBuf> {
        let path = self.path_for(key);
        if !path.is_file() {
            return None;
        }
        // Best effort: the daemon may be holding the file open, which only affects LRU order.
        if let Ok(file) = File::options().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(path)
    }

    /// All entries, least recently used first.
    pub fn entries(&self) -> io::Result<Vec<Entry>> {
        let mut entries = Vec::new();
        for item in fs::read_dir(&self.dir)? {
            let item = item?;
            let path = item.path();
            // An entry can vanish between listing and stat when another converter evicts it.
            let Ok(meta) = item.metadata() else { continue };
            if meta.is_file() && path.extension().is_some_and(|e| e == "gwall") {
                entries.push(Entry { path, bytes: meta.len(), last_used: meta.modified()? });
            }
        }
        entries.sort_by(|a, b| (a.last_used, &a.path).cmp(&(b.last_used, &b.path)));
        Ok(entries)
    }

    /// Deletes least-recently-used entries until the cache fits its cap. `keep` is never deleted,
    /// and entries that are in use are skipped in favour of the next oldest.
    pub fn evict(&self, keep: Option<&Path>) -> io::Result<Evicted> {
        self.sweep_temporaries()?;
        self.shrink_to(self.max_bytes, keep)
    }

    /// Deletes every entry that is not in use.
    pub fn clear(&self) -> io::Result<Evicted> {
        self.sweep_temporaries()?;
        self.shrink_to(0, None)
    }

    fn shrink_to(&self, cap: u64, keep: Option<&Path>) -> io::Result<Evicted> {
        let entries = self.entries()?;
        let mut total: u64 = entries.iter().map(|e| e.bytes).sum();
        let mut evicted = Evicted::default();
        for entry in entries {
            if total <= cap {
                break;
            }
            if keep == Some(entry.path.as_path()) || fs::remove_file(&entry.path).is_err() {
                continue;
            }
            total -= entry.bytes;
            evicted.files += 1;
            evicted.bytes += entry.bytes;
        }
        Ok(evicted)
    }

    fn sweep_temporaries(&self) -> io::Result<()> {
        for item in fs::read_dir(&self.dir)?.flatten() {
            let path = item.path();
            let stale = path.extension().is_some_and(|e| e == "tmp")
                && item
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > STALE_TEMP));
            if stale {
                let _ = fs::remove_file(path);
            }
        }
        Ok(())
    }
}

/// Stable 128-bit FNV-1a, rendered as hex, for cache keys.
pub fn key(parts: &[&[u8]]) -> String {
    let mut hash = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d_u128;
    let mut eat = |b: u8| {
        hash = (hash ^ b as u128).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    };
    for part in parts {
        // Length-prefix each part so ("ab", "c") and ("a", "bc") differ.
        (part.len() as u64).to_le_bytes().into_iter().for_each(&mut eat);
        part.iter().copied().for_each(&mut eat);
    }
    format!("{hash:032x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(cache: &Cache, key: &str, bytes: usize, age_secs: u64) -> PathBuf {
        let path = cache.path_for(key);
        fs::write(&path, vec![0; bytes]).unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age_secs)).unwrap();
        path
    }

    fn cache(max: u64) -> (tempfile::TempDir, Cache) {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path().join("cache"), max).unwrap();
        (dir, cache)
    }

    #[test]
    fn evicts_oldest_first_and_stops_at_the_cap() {
        let (_dir, cache) = cache(250);
        let oldest = put(&cache, "a", 100, 300);
        let middle = put(&cache, "b", 100, 200);
        let newest = put(&cache, "c", 100, 100);
        assert_eq!(cache.evict(None).unwrap(), Evicted { files: 1, bytes: 100 });
        assert!(!oldest.exists() && middle.exists() && newest.exists());
        assert_eq!(cache.evict(None).unwrap(), Evicted::default(), "already under the cap");
    }

    #[test]
    fn a_hit_protects_an_entry() {
        let (_dir, cache) = cache(150);
        let a = put(&cache, "a", 100, 300);
        let b = put(&cache, "b", 100, 200);
        assert_eq!(cache.get("a"), Some(a.clone()));
        assert_eq!(cache.get("missing"), None);
        cache.evict(None).unwrap();
        assert!(a.exists() && !b.exists());
    }

    #[test]
    fn the_entry_just_written_survives_even_when_oversized() {
        let (_dir, cache) = cache(50);
        let old = put(&cache, "old", 40, 10);
        let new = put(&cache, "new", 100, 20);
        cache.evict(Some(&new)).unwrap();
        assert!(new.exists() && !old.exists());
    }

    #[cfg(windows)]
    #[test]
    fn a_wallpaper_in_use_is_skipped() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_dir, cache) = cache(150);
        let playing = put(&cache, "playing", 100, 300);
        let idle = put(&cache, "idle", 100, 100);
        let _held = File::options().read(true).share_mode(1).open(&playing).unwrap();
        assert_eq!(cache.evict(None).unwrap().files, 1);
        assert!(playing.exists() && !idle.exists());
    }

    #[test]
    fn only_wallpapers_and_stale_temporaries_are_touched() {
        let (_dir, cache) = cache(0);
        let foreign = cache.dir().join("notes.txt");
        let fresh = cache.dir().join("x.gwall.1.tmp");
        let stale = cache.dir().join("y.gwall.2.tmp");
        for p in [&foreign, &fresh, &stale] {
            fs::write(p, b"data").unwrap();
        }
        let file = File::options().write(true).open(&stale).unwrap();
        file.set_modified(SystemTime::now() - STALE_TEMP * 2).unwrap();
        drop(file);
        put(&cache, "a", 10, 0);
        assert_eq!(cache.clear().unwrap().files, 1);
        assert!(foreign.exists() && fresh.exists() && !stale.exists());
    }

    #[test]
    fn keys_are_stable_and_unambiguous() {
        assert_eq!(key(&[]), "6c62272e07bb014262b821756295c58d");
        assert_eq!(key(&[b"a", b"b"]), key(&[b"a", b"b"]));
        assert_ne!(key(&[b"ab", b"c"]), key(&[b"a", b"bc"]));
    }
}
