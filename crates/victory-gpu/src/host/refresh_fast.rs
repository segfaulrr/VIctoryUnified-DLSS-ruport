//! Hot-path lock/atomic contention reduction for `Batch::refresh_front` /
//! `Batch::flush_all`, `watch::ask_ahead`, and `card_steps` (`VICTORY_REFRESH_FAST`).
//!
//! - `VICTORY_REFRESH_FAST=1`: always enabled.
//! - `VICTORY_REFRESH_FAST=abba` (or `compare`): in-world 4x4 ABBA comparison
//!   (`OFF / ON / ON / OFF`) after 3 dense gameplay warmup intervals.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

const BLOCKS: [bool; 4] = [false, true, true, false];
const WARMUP: u8 = 3;
const SLOTS: u8 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Off,
    On,
    Compare,
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = match std::env::var("VICTORY_REFRESH_FAST")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "1" | "on" | "true" => Mode::On,
            "abba" | "compare" => Mode::Compare,
            _ => Mode::Off,
        };
        ACTIVE.store(mode == Mode::On, Relaxed);
        mode
    })
}

#[inline]
pub(crate) fn active() -> bool {
    let _ = mode();
    ACTIVE.load(Relaxed)
}

#[derive(Default)]
struct Schedule {
    warm: u8,
    interval: u8,
}

impl Schedule {
    fn advance(&mut self, dense: bool) -> Option<(u8, u8, bool)> {
        if self.warm < WARMUP {
            self.warm = if dense { self.warm + 1 } else { 0 };
            return None;
        }
        let total = BLOCKS.len() as u8 * SLOTS;
        if self.interval >= total {
            return None;
        }
        let block = self.interval / SLOTS;
        let slot = self.interval % SLOTS;
        self.interval += 1;
        let next = BLOCKS.get(usize::from(self.interval / SLOTS)).copied().unwrap_or(false);
        Some((block, slot, next))
    }
}

pub(crate) fn report(draws: f64, fps: f64, prep_ms: f64, refresh_ms: f64, card_steps_ms: f64, watch_ms: f64) {
    if mode() != Mode::Compare {
        return;
    }
    static SCHEDULE: Mutex<Schedule> = Mutex::new(Schedule { warm: 0, interval: 0 });
    let mut schedule = SCHEDULE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((block, slot, next)) = schedule.advance(draws >= 3000.0 && fps >= 8.0) {
        let enabled = BLOCKS[usize::from(block)];
        tracing::info!(
            block,
            slot,
            enabled,
            draws,
            fps,
            prep_ms,
            refresh_ms,
            card_steps_ms,
            watch_ms,
            "refresh_fast comparison interval ended"
        );
        ACTIVE.store(next, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abba_schedule_runs_all_sixteen_intervals_after_warmup() {
        let mut s = Schedule::default();
        for dense in [true, false, true, true, true] {
            assert_eq!(s.advance(dense), None);
        }
        for i in 0..16u8 {
            let block = i / 4;
            let next = BLOCKS.get(usize::from((i + 1) / 4)).copied().unwrap_or(false);
            assert_eq!(s.advance(false), Some((block, i % 4, next)));
        }
        assert_eq!(s.advance(true), None);
    }
}
