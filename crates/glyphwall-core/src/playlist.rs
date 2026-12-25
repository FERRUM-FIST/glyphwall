//! Which wallpaper comes after which, and how often one changes by itself.

use crate::config::Wallpaper;
use std::ops::RangeInclusive;

/// The pauses offered in the menus; zero: never by itself.
pub const PAUSES: [(u32, &str); 6] =
    [(0, "Never"), (5, "5 min"), (15, "15 min"), (30, "30 min"), (60, "1 hour"), (1440, "1 day")];
/// What `config.ini` accepts, in minutes: up to a week.
pub const MINUTES: RangeInclusive<u32> = 0..=10_080;

/// Everything to try after `current`, best first. `all` is the whole library in menu order and
/// `chosen` the playlist; an empty one, or one of which nothing is left, means all of them.
/// With a `seed` the order is shuffled.
pub fn following(current: &Wallpaper, all: &[Wallpaper], chosen: &[Wallpaper], seed: Option<u64>) -> Vec<Wallpaper> {
    let mut pool: Vec<Wallpaper> = chosen.iter().filter(|w| all.contains(w)).cloned().collect();
    if pool.is_empty() {
        pool = all.to_vec();
    }
    if let Some(at) = pool.iter().position(|w| w == current) {
        pool.rotate_left(at);
        pool.remove(0);
    }
    if let Some(seed) = seed {
        // Fisher-Yates over a xorshift, which must not start at zero.
        let mut state = seed | 1;
        for i in (1..pool.len()).rev() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            pool.swap(i, (state % (i as u64 + 1)) as usize);
        }
    }
    pool
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walls(names: &[&str]) -> Vec<Wallpaper> {
        names.iter().map(|n| Wallpaper::File(n.into())).collect()
    }

    #[test]
    fn goes_round_in_the_order_of_the_list() {
        let all = walls(&["a", "b", "c", "d"]);
        let next = |current: &str, chosen: &[&str]| following(&walls(&[current])[0], &all, &walls(chosen), None);
        assert_eq!(next("b", &[]), walls(&["c", "d", "a"]));
        assert_eq!(next("d", &["d", "a"]), walls(&["a"]));
        // One that is not on the list leads to its start; files that are gone are left out.
        assert_eq!(next("b", &["c", "gone", "a"]), walls(&["c", "a"]));
        assert_eq!(next("a", &["gone"]), walls(&["b", "c", "d"]));
    }

    #[test]
    fn shuffling_keeps_every_wallpaper_and_never_the_current_one() {
        let all = walls(&["a", "b", "c", "d", "e", "f"]);
        let mut firsts = std::collections::HashSet::new();
        for seed in 0..200 {
            let mut order = following(&all[0], &all, &[], Some(seed * 7919));
            firsts.insert(order[0].clone());
            order.sort_by_key(Wallpaper::name);
            assert_eq!(order, all[1..]);
        }
        assert_eq!(firsts.len(), 5);
    }
}
