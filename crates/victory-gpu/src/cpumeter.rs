//! (`VICTORY_CPU_METER=1`) Where a frame's time goes on the host's own CPU.
//!
//! The title's frames here are bound by the host's work, not by the card: the
//! time of a frame follows the number of draws almost exactly (one run of
//! 2026-11-28 on an RTX 4070 Ti SUPER: 3,271 draws at 35.8 ms, 5,380 at 42.3,
//! 7,631 at 47.2 — about 27 ms a frame before a single draw, plus 2.6 us
//! each). Nothing in the tree measured that: `VICTORY_PASS_TIMES` times the
//! card's passes and needs the diagnostics build. These are the host's own
//! times and work in a release one.
//!
//! The spans nest — `Bind` holds `Tables` — so read each as "of the frame",
//! never as shares that add up to it.
//!
//! Off by default. With the switch unset, [`span`] is one load of a
//! `OnceLock<bool>` and returns `None`; the guard it would return is the only
//! thing that reads the clock, so nothing is paid for leaving it off.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// A part of the frame the meter counts.
#[derive(Clone, Copy)]
pub(crate) enum Part {
    /// Everything a draw or dispatch binds before it runs.
    Bind = 0,
    /// The descriptor tables of that bind.
    Tables = 1,
    /// The pass over the heap's buffer views.
    HeapPass = 2,
    /// A draw, from the title's call to its end.
    Draw = 3,
    /// A dispatch, the same.
    Dispatch = 4,
    /// Showing the finished frame.
    Present = 5,
}

const N: usize = 6;
const NAMES: [&str; N] = ["bind", "of it tables", "heap pass", "draw", "dispatch", "present"];

static NS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
static HITS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CPU_METER").is_some_and(|v| v == "1"))
}

/// Counts the time until it is dropped against `part`.
pub(crate) struct Span {
    part: usize,
    at: Instant,
}

impl Drop for Span {
    fn drop(&mut self) {
        NS[self.part].fetch_add(self.at.elapsed().as_nanos() as u64, Relaxed);
        HITS[self.part].fetch_add(1, Relaxed);
    }
}

/// `None` while the meter is off, so a call site costs one load.
pub(crate) fn span(part: Part) -> Option<Span> {
    if !on() {
        return None;
    }
    Some(Span { part: part as usize, at: Instant::now() })
}

/// The report for the frame lines, over `frames` frames; `None` while the
/// meter is off. Reading it clears the counters.
pub(crate) fn line(frames: f64) -> Option<String> {
    if !on() || frames <= 0.0 {
        return None;
    }
    let mut out = String::from(
        "host time a frame (VICTORY_CPU_METER=1; the spans nest, bind holds tables, so they do not add up):",
    );
    let mut counted = 0.0f64;
    for i in 0..N {
        let ns = NS[i].swap(0, Relaxed) as f64;
        let hits = HITS[i].swap(0, Relaxed) as f64;
        let ms = ns / 1e6 / frames;
        if i != Part::Tables as usize {
            counted += ms;
        }
        out.push_str(&format!(" {} {:.2} ms in {:.0} calls;", NAMES[i], ms, hits / frames));
    }
    out.push_str(&format!(" measured in all {counted:.2} ms a frame"));
    Some(out)
}