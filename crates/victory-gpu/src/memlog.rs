//! `VICTORY_MEMORY_LOG=1`: where each host copy of title memory lives (the
//! card's own memory, the card's memory the CPU maps, the PC's memory the
//! card reads over the bus, or the title's memory itself) and what it costs
//! there: the CPU's refreshes from title memory (bytes, time), how often
//! lists bind it (the card reads it), what goes up to the card's side and
//! what shaders wrote that comes back. For choosing, copy by copy, between
//! the PC's memory and the card's: a copy bound by few draws and refreshed
//! whole every frame may cost less read over the bus than sent up; one bound
//! by thousands of draws belongs on the card.
//!
//! Every five seconds: one line per kind of place, per frame. Every ten
//! seconds or so, a CSV of every copy since the start (`VICTORY_MEMORY_LOG_FILE`,
//! else `victory-memory-<pid>.csv` in the working folder), rewritten whole.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Whether the log is asked for.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("VICTORY_MEMORY_LOG").is_ok_and(|v| v.trim() == "1"))
}

/// Where a copy's buffer (what shaders see) lies.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// The card's own memory, filled from a CPU side in the PC's memory.
    Card,
    /// The card's own memory, mapped by the CPU (a resizable BAR).
    CardMapped,
    /// The PC's memory: shaders read it over the bus.
    Pc,
    /// The title's memory itself (`crate::inplace`): nothing copied.
    InPlace,
    Unknown,
}

impl Place {
    const ALL: [Place; 5] = [Place::Card, Place::CardMapped, Place::Pc, Place::InPlace, Place::Unknown];

    fn name(self) -> &'static str {
        match self {
            Place::Card => "card",
            Place::CardMapped => "card-mapped",
            Place::Pc => "pc",
            Place::InPlace => "in-place",
            Place::Unknown => "unknown",
        }
    }

    fn index(self) -> usize {
        Place::ALL.iter().position(|&p| p == self).unwrap_or(4)
    }
}

/// What a copy is, told by the copy itself when first seen.
pub(crate) struct Info {
    pub(crate) start: u64,
    pub(crate) len: u64,
    pub(crate) place: Place,
    /// A window of title memory outside buffers (4 MiB grid), not a buffer's copy.
    pub(crate) window: bool,
}

/// Since the start, of one copy.
#[derive(Default, Clone)]
struct Row {
    start: u64,
    len: u64,
    place: usize,
    window: bool,
    /// Whether shaders were declared to write it (seen at any event).
    written: bool,
    refreshes: u64,
    refreshed_bytes: u64,
    refresh_ns: u64,
    /// Refreshes that copied nothing.
    empty_refreshes: u64,
    /// Binds by recording threads, and of those the first in a list.
    binds: u64,
    lists: u64,
    up_bytes: u64,
    fetched_bytes: u64,
    first_frame: u64,
    last_frame: u64,
}

const SHARDS: usize = 16;

static ROWS: [Mutex<Option<HashMap<u64, Row>>>; SHARDS] = [const { Mutex::new(None) }; SHARDS];

/// Since the last frame-rate line, per kind of place: refreshes, bytes,
/// ns, binds, lists, up bytes, fetched bytes.
static NOW: [[AtomicU64; 7]; 5] = [const { [const { AtomicU64::new(0) }; 7] }; 5];

/// Frames in the world (more than 300 draws a frame) counted by the
/// frame-rate lines since the start: only what happens there is counted
/// (menus and loading screens run hundreds of frames a second and would
/// thin every per-frame figure out).
static FRAMES: AtomicU64 = AtomicU64::new(0);

/// Whether the last frame-rate line was of frames in the world.
static IN_WORLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn frame() -> u64 {
    crate::frame::current()
}

/// The copy's row, made from `info` when first seen; `None` outside the world.
fn with_row(info: impl FnOnce() -> Info, id: u64, f: impl FnOnce(&mut Row)) -> Option<usize> {
    if !IN_WORLD.load(Ordering::Relaxed) {
        return None;
    }
    let mut shard = ROWS[(id as usize) % SHARDS].lock().unwrap_or_else(|e| e.into_inner());
    let map = shard.get_or_insert_with(HashMap::new);
    let row = map.entry(id).or_insert_with(|| {
        let i = info();
        Row {
            start: i.start,
            len: i.len,
            place: i.place.index(),
            window: i.window,
            first_frame: frame(),
            ..Row::default()
        }
    });
    row.last_frame = frame();
    f(row);
    Some(row.place)
}

fn add_now(place: Option<usize>, what: usize, n: u64) {
    if let Some(place) = place {
        NOW[place][what].fetch_add(n, Ordering::Relaxed);
    }
}

/// A refresh of the copy from title memory copied `bytes` in `ns`.
pub(crate) fn refreshed(id: u64, info: impl FnOnce() -> Info, written: bool, bytes: u64, ns: u64) {
    let place = with_row(info, id, |r| {
        r.refreshes += 1;
        r.refreshed_bytes += bytes;
        r.refresh_ns += ns;
        r.empty_refreshes += u64::from(bytes == 0);
        r.written |= written;
    });
    add_now(place, 0, 1);
    add_now(place, 1, bytes);
    add_now(place, 2, ns);
}

/// A recording thread bound the copy for a list (`first`: the first time
/// in that list).
pub(crate) fn bound(id: u64, info: impl FnOnce() -> Info, first: bool) {
    let place = with_row(info, id, |r| {
        r.binds += 1;
        r.lists += u64::from(first);
    });
    add_now(place, 3, 1);
    add_now(place, 4, u64::from(first));
}

/// `bytes` of the copy's CPU side went up to its card side.
pub(crate) fn up(id: u64, info: impl FnOnce() -> Info, bytes: u64) {
    let place = with_row(info, id, |r| r.up_bytes += bytes);
    add_now(place, 5, bytes);
}

/// `bytes` shaders wrote in the copy came back to the PC.
pub(crate) fn fetched(id: u64, info: impl FnOnce() -> Info, bytes: u64) {
    let place = with_row(info, id, |r| {
        r.fetched_bytes += bytes;
        r.written = true;
    });
    add_now(place, 6, bytes);
}

/// For the frame-rate line, over `frames` frames of `draws` draws each: a
/// line per kind of place; the CSV every ten seconds or so.
pub(crate) fn report(frames: f64, draws: f64) {
    if !on() {
        return;
    }
    let world = draws > 300.0;
    IN_WORLD.store(world, Ordering::Relaxed);
    let all = if world {
        FRAMES.fetch_add(frames as u64, Ordering::Relaxed) + frames as u64
    } else {
        FRAMES.load(Ordering::Relaxed)
    };
    if !world {
        // Nothing counted out of the world, and no line.
        return;
    }
    // (Called about once a second: a line every five.)
    static PENDING: Mutex<(f64, Option<std::time::Instant>)> = Mutex::new((0.0, None));
    let f = {
        let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        pending.0 += frames;
        let since = *pending.1.get_or_insert_with(std::time::Instant::now);
        if since.elapsed() < std::time::Duration::from_secs(5) {
            return;
        }
        let f = pending.0.max(1.0);
        *pending = (0.0, Some(std::time::Instant::now()));
        f
    };
    let mut parts = Vec::new();
    for place in Place::ALL {
        let n: [u64; 7] = std::array::from_fn(|i| NOW[place.index()][i].swap(0, Ordering::Relaxed));
        if n.iter().all(|&v| v == 0) {
            continue;
        }
        parts.push(format!(
            "{}: {:.0} refreshes {:.2} MB in {:.2} ms, {:.0} binds in {:.0} lists, {:.2} MB up, {:.2} MB back",
            place.name(),
            n[0] as f64 / f,
            n[1] as f64 / 1e6 / f,
            n[2] as f64 / 1e6 / f,
            n[3] as f64 / f,
            n[4] as f64 / f,
            n[5] as f64 / 1e6 / f,
            n[6] as f64 / 1e6 / f
        ));
    }
    tracing::info!("memory log per frame (VICTORY_MEMORY_LOG): {}", parts.join("; "));
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let due = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let due = last.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(10));
        if due {
            *last = Some(std::time::Instant::now());
        }
        due
    };
    if due {
        write_csv(all);
    }
}

fn path() -> std::path::PathBuf {
    std::env::var_os("VICTORY_MEMORY_LOG_FILE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(format!("victory-memory-{}.csv", std::process::id())))
}

/// Every copy since the start, the most costly first.
fn write_csv(frames: u64) {
    let mut rows: Vec<Row> = ROWS
        .iter()
        .flat_map(|s| s.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|m| m.values().cloned().collect::<Vec<_>>()).unwrap_or_default())
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.refresh_ns + r.up_bytes / 4));
    let mut out = String::with_capacity(rows.len() * 160 + 512);
    out.push_str(&format!("# VICTORY_MEMORY_LOG frames={frames} (in the world only) copies={}\n", rows.len()));
    out.push_str(
        "start,len,place,window,written,first_frame,last_frame,refreshes,empty_refreshes,refreshed_bytes,refresh_ns,binds,lists,up_bytes,fetched_bytes\n",
    );
    for r in &rows {
        out.push_str(&format!(
            "{:#x},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            r.start,
            r.len,
            Place::ALL[r.place].name(),
            u8::from(r.window),
            u8::from(r.written),
            r.first_frame,
            r.last_frame,
            r.refreshes,
            r.empty_refreshes,
            r.refreshed_bytes,
            r.refresh_ns,
            r.binds,
            r.lists,
            r.up_bytes,
            r.fetched_bytes
        ));
    }
    let path = path();
    let tmp = path.with_extension("csv.tmp");
    if std::fs::write(&tmp, out).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}
