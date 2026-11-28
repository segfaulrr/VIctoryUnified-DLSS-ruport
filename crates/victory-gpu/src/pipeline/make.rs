//! Host pipelines are made by workers, not by the title thread that first
//! records a draw with them. Translating a shader and the host driver's
//! compile take from milliseconds to seconds each (structurisation of the
//! biggest compute programs ~0.4 s, some driver compiles 3.4 s), and
//! the title's first world frame wants over 1,200 new pipelines: made
//! on its recording threads, that frame took more than 30 s and the
//! title's GPU watchdog ended the run (decision 0007, "Pipelines made off
//! the title's threads").
//!
//! A first use queues the pipeline and waits for it within a budget per
//! frame, so the cheap ones (menus, one-off passes such as a colour-grading
//! bake) are there at once as before; past the budget a draw or dispatch
//! whose pipeline is not ready is dropped, as an untranslated one is.
//!
//! The default budget is half a second per title frame. A pass the title
//! runs only once and whose pipeline takes longer is lost. Passes over the
//! screen (no vertex input, no depth) have workers and a longer budget of
//! their own ([`screen_budget`]): the title fills its lighting tables with
//! such draws once, at the world's first frame, and behind a world's worth of
//! pipelines they were dropped; that run had no lamps and no diffuse light to
//! its end (run textures-d2, the first after a new translation; Belobug
//! 18e57db8 found the same).

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Shader;
use super::host::{GraphicsState, HostPipeline};

/// What a host pipeline is made from, and the host pipeline once made.
pub(crate) struct Pending {
    shaders: Vec<Arc<Shader>>,
    pub(crate) graphics: Option<Box<GraphicsState>>,
    queue_state: AtomicU8,
    /// Taken by a worker from [`Queue::slow`].
    was_slow: AtomicBool,
    made: OnceLock<Option<HostPipeline>>,
    /// An exact recipe match on this device. Verify the shader bytes and graphics state once.
    prepared: OnceLock<Option<&'static Pending>>,
    /// What identifies it across runs (shader containers and state), and
    /// whether a draw or dispatch has requested it yet.
    key: String,
    used: AtomicBool,
    /// A draw missed its in-world budget. Later uses poll the native result while the worker runs.
    deferred: OnceLock<Instant>,
    /// A pass over the screen ([`GraphicsState::screen_pass`]) or a confirmed
    /// opening-scene / bake producer that must never sit behind cold RT shaders.
    screen: bool,
    /// Confirmed first-scene / bake producer prepared early even on a cold cache.
    scene_input: bool,
    /// Why this pipeline is intentionally skipped (e.g. RT resolve without BVH).
    left_out: Option<&'static str>,
}

fn named(shaders: &[Arc<Shader>], name: &[u8]) -> bool {
    shaders
        .iter()
        .any(|s| s.stage == "compute" && s.container.windows(name.len()).any(|w| w == name))
}

/// Shader hashes whose pipelines are left out in every build
/// (`VICTORY_LEAVE_OUT=<16 hex digits>[,..]`; `VICTORY_SKIP_PIPELINES` does
/// the same in diagnostics builds only). The decal heap's
/// `CS_DefragHeap_ComputeRelocations` (02384a60fda6f2d0), translatable for
/// 32-lane hosts through host waves that meet by spinning, took 11.85 ms of
/// the card a frame in the first gameplay area (timing run, 2026-11-26).
fn leave_out() -> &'static [String] {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(|| {
        std::env::var("VICTORY_LEAVE_OUT")
            .unwrap_or_default()
            .split(',')
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .collect()
    })
}

/// The light in the water's volume, in tiles (`water_shading:CS_TransmissionVolumetrics_Tiled`
/// and `_Tiled_LocalLights`, GTA VI 1.0.2.1): programs of one 64-lane wave a group, which a
/// host of 32-lane waves gets in the wave-wide form only (`victory_shader::emit`, 4 and 7
/// branches taken wave-wide). In that form they leave whole tiles of open water dark, around
/// boats, along shores and under bridges, and take about 15 ms of the card a frame (RTX 5070,
/// runs r_water1 and r_water3 of 2026-11-26: 25 fps with them, 30 without, the blocks gone;
/// fxceless/victory-fork's README of 2026-11-27 names the same two programs and form). Left
/// out there, the water has no light of its own depth (darker, bluer) and no blocks.
/// foxhound 0.2.0-pre.3 fixed the blocks (64-lane programs on 32-lane waves:
/// `VICTORY_LOOPS_WAVE`, `VICTORY_LDS_FIRST_INIT`), so they run now unless
/// `VICTORY_WATER_LIGHT=0` (an empty value, an earlier version's saved OFF, runs them too).
const WATER_LIGHT: [&str; 2] = ["5dc3b25986622949", "6f225b641c5b0708"];

fn water_light_left_out(shaders: &[Arc<Shader>]) -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| std::env::var_os("VICTORY_WATER_LIGHT").is_some_and(|v| v == "0"))
        && victory_shader::emit::host_settings()[0] == 32
        && shaders.iter().any(|s| WATER_LIGHT.contains(&s.hash.as_str()))
}

fn left_out(shaders: &[Arc<Shader>]) -> Option<&'static str> {
    if !leave_out().is_empty() && shaders.iter().any(|s| leave_out().contains(&s.hash)) {
        return Some("named in VICTORY_LEAVE_OUT, left out");
    }
    if water_light_left_out(shaders) {
        return Some("the water's tiled light on a host of 32-lane waves, left out (VICTORY_WATER_LIGHT=0)");
    }
    static SKIP_RT_RESOLVE: OnceLock<bool> = OnceLock::new();
    let skip_rt = *SKIP_RT_RESOLVE.get_or_init(|| {
        let builder = std::env::var_os("VICTORY_BVH_BUILDER").is_some_and(|v| v == "1");
        if builder {
            return false;
        }
        // Without BVH, ~1,000 CS_RaytracingResolve shaders shade no hits while
        // clogging the cold compiler queue; skip unless VICTORY_RT_RESOLVE=1.
        std::env::var_os("VICTORY_RT_RESOLVE").is_none_or(|v| v == "0")
    });
    if skip_rt && named(shaders, b"CS_RaytracingResolve") {
        return Some("shades ray-tracing hits without BVH, left out");
    }
    // The screen probes' ray activation runs without the structure builder
    // too: left out, the probes kept stale values and surfaces lit mostly by
    // them took a magenta or violet cast (papers on a wall, irises), at no
    // frame-rate gain (bisected and measured by a tester, issue #2 of the
    // public repository, 2026-11-27). `VICTORY_ACTIVATE_RAYS=0`: left out,
    // as before.
    static SKIP_ACTIVATE_RAYS: OnceLock<bool> = OnceLock::new();
    let skip_activate =
        *SKIP_ACTIVATE_RAYS.get_or_init(|| std::env::var_os("VICTORY_ACTIVATE_RAYS").is_some_and(|v| v == "0"));
    if skip_activate && named(shaders, b"CS_ScreenProbes_ActivateRays") {
        return Some("ray activation shader without BVH, left out");
    }
    None
}

/// Confirmed first-scene producers. Prepare these at creation even on a cold
/// launch so cutscene lighting, tiling, and bakes never miss their first frame.
fn scene_input(shaders: &[Arc<Shader>]) -> bool {
    shaders.iter().any(|s| {
        matches!(
            s.hash.as_str(),
            "970c4fbb3b017c0e"
                | "068c90badc86f1fd"
                | "e4a7e088c7780ce8"
                | "ebe4e53f031f5249"
                | "2cc4c197ee29e291"
                | "369cbe906ea72764"
        ) || crate::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str())
    })
}

// SAFETY: D3D12 objects are free-threaded; the graphics state (whose input
// elements point into its own names) is only read after creation.
unsafe impl Send for Pending {}
// SAFETY: as above.
unsafe impl Sync for Pending {}

impl Pending {
    pub(crate) fn new(shaders: Vec<Arc<Shader>>, graphics: Option<Box<GraphicsState>>) -> Pending {
        let mut key = blake3::Hasher::new();
        for s in &shaders {
            key.update(s.stage.as_bytes());
            key.update(s.hash.as_bytes());
        }
        key.update(graphics.as_ref().map(|g| g.describe()).unwrap_or_default().as_bytes());
        let scene_input = scene_input(&shaders);
        let screen = (graphics.as_ref().is_some_and(|g| g.screen_pass())
            && shaders.iter().all(|s| s.stage != "mesh"))
            || scene_input;
        let left_out = left_out(&shaders);
        Pending {
            screen,
            scene_input,
            left_out,
            shaders,
            graphics,
            queue_state: AtomicU8::new(NOT_QUEUED),
            was_slow: AtomicBool::new(false),
            made: OnceLock::new(),
            prepared: OnceLock::new(),
            key: key.finalize().to_hex()[..32].to_owned(),
            used: AtomicBool::new(false),
            deferred: OnceLock::new(),
        }
    }

    pub(super) fn key(&self) -> &str {
        &self.key
    }

    fn prepared(&self) -> Option<&'static Pending> {
        *self.prepared.get_or_init(|| super::known::prepared_for(self, &self.shaders))
    }

    fn finished_preload(&self) -> Option<&'static HostPipeline> {
        self.prepared()?.made.get()?.as_ref()
    }

    fn make(&self) {
        self.make_with(|| {
            let began = Instant::now();
            if let Some(prior) = self.prepared() {
                let finished_before = prior.made.get().is_some_and(Option::is_some);
                // This runs on a compilation worker. If both creations meet,
                // OnceLock elects one builder. A refusal still allows the
                // actual title object to try its own ordinary creation below.
                prior.make();
                if let Some(Some(pipeline)) = prior.made.get() {
                    tracing::info!(key=self.key(), finished_before, elapsed_us=began.elapsed().as_micros() as u64,
                        "reused a previously stalled pipeline in the same device");
                    return Some(pipeline.clone());
                }
            }
            let made = HostPipeline::new(&self.shaders, self.graphics.as_deref());
            super::library::note_time(&self.key, began.elapsed().as_millis() as u64);
            made
        });
    }

    fn make_with(&self, build: impl FnOnce() -> Option<HostPipeline>) {
        self.made.get_or_init(|| {
            // A failed translation must complete this queue entry and wake its waiters:
            // a panic left `made` empty for ever and the worker thread gone with it.
            let native = match catch_unwind(AssertUnwindSafe(build)) {
                Ok(pipeline) => pipeline,
                Err(_) => {
                    tracing::warn!(shaders = ?self.shaders, "host pipeline build panicked");
                    None
                }
            };
            if let Some(first_miss) = self.deferred.get() && trace_waits() {
                tracing::info!(key=%self.key, unavailable_us=first_miss.elapsed().as_micros() as u64,
                    ready=native.is_some(), "cold gameplay pipeline finished after a deferred draw");
            }
            native
        });
        let (lock, done) = &DONE;
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        done.notify_all();
    }
}

/// Why a pipeline has no host pipeline (diagnostics): left out on purpose
/// ([`left_out`]), its shaders that do not translate, else "refused" or
/// "being made"; `None` if it has one. (A pipeline left out is never made:
/// it was counted as "being made" in every frame, some 630 indirect
/// ray-tracing resolves a frame in gameplay, while no pipeline was queued.)
#[cfg(feature = "diagnostics")]
pub(crate) fn missing(p: &Pending) -> Option<String> {
    if let Some(why) = p.left_out {
        return Some(format!("left out on purpose: {why}"));
    }
    match p.made.get() {
        Some(Some(_)) => None,
        None if p.finished_preload().is_some() => None,
        None => Some("being made".into()),
        Some(None) => {
            let failed: Vec<String> = p
                .shaders
                .iter()
                .filter(|s| matches!(s.translated.get(), Some(None)))
                .map(|s| format!("{} {}", s.stage, s.hash))
                .collect();
            Some(if failed.is_empty() {
                format!("refused {:?}", p.shaders)
            } else {
                failed.join(" + ")
            })
        }
    }
}

/// The hashes of the shaders `p` is made of.
pub(crate) fn hashes(p: &Pending) -> String {
    let hashes: Vec<&str> = p.shaders.iter().map(|s| s.hash.as_str()).collect();
    hashes.join("+")
}

/// Signalled whenever a worker has made a pipeline.
static DONE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// Waiting allowed per title frame, over all threads.
fn wait_budget() -> Duration {
    static BUDGET: OnceLock<Duration> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let millis = std::env::var("VICTORY_PIPELINE_WAIT_MS")
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok())
            .unwrap_or(500);
        tracing::info!(millis, "host pipeline wait budget per frame");
        Duration::from_millis(millis)
    })
}

/// The shared allowance between two source presents in gameplay. Unset keeps the legacy policy.
fn world_budget() -> Option<Duration> {
    static BUDGET: OnceLock<Option<Duration>> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let millis = std::env::var("VICTORY_WORLD_PIPELINE_WAIT_MS").ok()?.trim().parse::<u64>().ok()?;
        tracing::info!(millis, "ordinary pipeline wait budget per source present in gameplay");
        Some(Duration::from_millis(millis))
    })
}

#[derive(Default)]
struct WorldWindow {
    present: u64,
    scene_grace: u8,
    spent: Duration,
}

impl WorldWindow {
    fn presented(&mut self, draws: u64) {
        self.present = self.present.wrapping_add(1);
        // A single sparse frame (e.g. while ordinary draws await PSOs) is still gameplay.
        self.scene_grace = if draws > 300 { 3 } else { self.scene_grace.saturating_sub(1) };
        self.spent = Duration::ZERO;
    }

    fn reserve(&mut self, budget: Duration) -> Option<(u64, Duration)> {
        if self.scene_grace == 0 { return None; }
        let left = budget.saturating_sub(self.spent);
        self.spent += left;
        Some((self.present, left))
    }

    fn refund(&mut self, present: u64, unused: Duration) {
        if self.present == present {
            self.spent = self.spent.saturating_sub(unused);
        }
    }
}

static WORLD: Mutex<WorldWindow> = Mutex::new(WorldWindow { present: 0, scene_grace: 0, spent: Duration::ZERO });

/// The title's present advances the window once. A generated display frame must
/// not replenish the allowance while the same source frame is being recorded.
pub(crate) fn source_present(draws: u64) {
    if world_budget().is_some() {
        WORLD.lock().unwrap_or_else(|e| e.into_inner()).presented(draws);
    }
}

/// Binding precedes the first draw on a command list. Only use asynchronous workers here.
pub(crate) fn bound(p: &Arc<Pending>) {
    if world_budget().is_some() && p.left_out.is_none() && p.made.get().is_none()
        && p.finished_preload().is_none() && workers() {
        start(p, REQUESTED);
    }
}

/// As [`wait_budget`], for passes over the screen (`VICTORY_SCREEN_WAIT_MS`,
/// 10 s; 0: like the others). Below the title's 30 s watchdog.
fn screen_budget() -> Duration {
    static BUDGET: OnceLock<Duration> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let millis = std::env::var("VICTORY_SCREEN_WAIT_MS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(10_000);
        Duration::from_millis(millis)
    })
}

/// Whether passes over the screen go before the others.
fn screens_first() -> bool {
    !screen_budget().is_zero()
}

/// Pipelines queued and not made yet.
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Draws and dispatches (direct and indirect) asked of a pipeline left out on
/// purpose ([`left_out`]), since the last [`take_left_out`].
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

/// See [`LEFT_OUT`] (for the frame line).
pub(crate) fn take_left_out() -> u64 {
    LEFT_OUT.swap(0, Ordering::Relaxed)
}

/// Pipelines queued and not made yet (for the frame line).
pub(crate) fn waiting() -> u64 {
    WAITING.load(Ordering::Relaxed)
}

/// The host pipeline if it is made (or is made within the frame's budget);
/// queues it on first use.
pub(crate) fn ready(p: &Arc<Pending>) -> Option<&HostPipeline> {
    if p.left_out.is_some() {
        LEFT_OUT.fetch_add(1, Ordering::Relaxed);
        return None;
    }
    // A still-pending pipeline was requested by the title too. Prewarm it
    // on the next launch, even if this run never got to use it.
    if !p.used.load(Ordering::Relaxed) && !p.used.swap(true, Ordering::Relaxed) {
        super::library::note_used(&p.key);
        if super::known::has_prepared(&p.key) {
            let ready = p.made.get().is_some_and(Option::is_some) || p.finished_preload().is_some();
            tracing::info!(key=p.key(), frame=crate::frame::current(), ready,
                "title first requested a previously stalled pipeline");
        }
    }
    if let Some(made) = p.made.get() { return made.as_ref(); }
    // The preload can finish after early() and before the worker gets the title object.
    // Its native PSO and root signature live for this device's lifetime.
    if let Some(native) = p.finished_preload() { return Some(native); }
    start(p, REQUESTED);
    wait(p, crate::frame::current());
    p.made.get().and_then(Option::as_ref).or_else(|| p.finished_preload())
}

/// Makes `p` on this thread if it is not made yet (waiting for a worker
/// that is making it); whether it has a host pipeline.
pub(crate) fn now(p: &Arc<Pending>) -> bool {
    if p.left_out.is_some() {
        return false;
    }
    p.make();
    p.made.get().is_some_and(|made| made.is_some())
}

/// At the title's creation of a pipeline: starts it at once if an earlier
/// run drew with it (during loading, so the world's first frames find it),
/// or if it is a confirmed opening-scene / bake producer.
pub(crate) fn early(p: &Arc<Pending>) {
    if p.left_out.is_some() {
        return;
    }
    if let Some(prior) = p.prepared() {
        // hand_out calls early before publishing the title object. A recipe
        // already made on this device needs neither a queue slot nor a wait.
        if let Some(Some(pipeline)) = prior.made.get() {
            let began = Instant::now();
            if p.made.set(Some(pipeline.clone())).is_ok() {
                tracing::info!(key=p.key(), finished_before=true, elapsed_us=began.elapsed().as_micros() as u64,
                    "reused a previously stalled pipeline in the same device");
            }
        } else {
            start(p, EARLY);
        }
        return;
    }
    if !p.shaders.is_empty() && (p.scene_input || super::library::wanted_early(&p.key)) {
        super::library::EARLY.fetch_add(1, Ordering::Relaxed);
        start(p, if p.scene_input { REQUESTED } else { EARLY });
    }
}

/// Queue a previously observed recipe on the normal workers. A configuration
/// with no worker threads leaves loading and on-demand compilation as before.
pub(super) fn preload(p: &Arc<Pending>) -> bool {
    if p.shaders.is_empty() || p.left_out.is_some() || !workers() { return false; }
    start(p, PREFETCH);
    true
}

/// Whether the frame's budget is one for all threads together: a thread
/// that waits takes what is left of it and gives back what it did not
/// use. Counted only when a wait had ended, the budget was one per thread:
/// each of the title's five recording threads began its first wait of a
/// frame with nothing counted yet and waited the whole half second, 2.5 s
/// of waiting in every frame in which pipelines were being made (runs
/// 34-49: "2504 ms waiting for pipelines" in each such frame).
/// On by default; `VICTORY_PIPELINE_WAIT_SHARED=0` counts as before.
fn shared_budget() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PIPELINE_WAIT_SHARED").is_none_or(|v| v != "0"))
}

/// Waits for `p` while frame `frame` has budget left.
fn wait(p: &Pending, frame: u64) {
    let screen = p.screen && screens_first();
    if !screen && let Some(budget) = world_budget() && wait_in_world(p, frame, &WORLD, budget) {
        return;
    }
    let budget = if screen { screen_budget() } else { wait_budget() };
    if budget.is_zero() {
        return;
    }
    // The frame the budget belongs to, and what was waited of it (or is
    // taken by a thread waiting now); of the passes over the screen too.
    static SPENT: [Mutex<(u64, Duration)>; 2] = [const { Mutex::new((u64::MAX, Duration::ZERO)) }; 2];
    let spent_of = &SPENT[usize::from(screen)];
    let shared = shared_budget();
    let left = {
        let mut spent = spent_of.lock().unwrap_or_else(|e| e.into_inner());
        if spent.0 != frame {
            *spent = (frame, Duration::ZERO);
        }
        let left = budget.saturating_sub(spent.1);
        if shared {
            spent.1 += left;
        }
        left
    };
    if left.is_zero() {
        return;
    }
    let elapsed = wait_for(p, left);
    let waited = elapsed.min(left);
    if elapsed >= Duration::from_millis(25) && trace_waits() {
        tracing::info!(frame, key=%p.key, screen, elapsed_us=elapsed.as_micros() as u64,
            budget_us=left.as_micros() as u64, ready=p.complete(), "frame waited on a host pipeline");
    }
    if screen && waited > Duration::from_millis(500) {
        tracing::info!(
            ms = waited.as_millis() as u64,
            made = p.complete(),
            shaders = ?p.shaders,
            "a pass over the screen was waited for (VICTORY_SCREEN_WAIT_MS=0: dropped past half a second a frame)"
        );
    }
    {
        let mut spent = spent_of.lock().unwrap_or_else(|e| e.into_inner());
        // A frame that began meanwhile has its own budget.
        if spent.0 == frame {
            if shared {
                spent.1 = spent.1.saturating_sub(left - waited);
            } else {
                spent.1 += waited;
            }
        }
    }
}

fn wait_in_world(p: &Pending, frame: u64, window: &Mutex<WorldWindow>, budget: Duration) -> bool {
    let (present, left) = {
        let mut world = window.lock().unwrap_or_else(|e| e.into_inner());
        if world.scene_grace != 0 && p.deferred.get().is_some() { return true; }
        let Some(slot) = world.reserve(budget) else { return false; };
        slot
    };
    let elapsed = if left.is_zero() { Duration::ZERO } else { wait_for(p, left) };
    if left > elapsed {
        window.lock().unwrap_or_else(|e| e.into_inner()).refund(present, left - elapsed);
    }
    if !p.complete() && p.deferred.set(Instant::now()).is_ok() && trace_waits() {
        tracing::info!(frame, present, key=%p.key, elapsed_us=elapsed.as_micros() as u64,
            budget_us=left.as_micros() as u64, "gameplay draw deferred for a cold host pipeline");
    }
    true
}

fn trace_waits() -> bool {
    static TRACE: OnceLock<bool> = OnceLock::new();
    *TRACE.get_or_init(|| std::env::var("VICTORY_PIPELINE_WAIT_TRACE").as_deref() == Ok("1"))
}

impl Pending {
    fn complete(&self) -> bool {
        self.made.get().is_some() || self.finished_preload().is_some()
    }
}

fn wait_for(p: &Pending, left: Duration) -> Duration {
    let started = Instant::now();
    let (lock, done) = &DONE;
    let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
    while !p.complete() {
        let rest = left.saturating_sub(started.elapsed());
        if rest.is_zero() { break; }
        held = done.wait_timeout(held, rest).unwrap_or_else(|e| e.into_inner()).0;
    }
    drop(held);
    let elapsed = started.elapsed();
    #[cfg(feature = "diagnostics")]
    crate::copystat::add(crate::copystat::C::PipelineWaitUs, elapsed.as_micros() as u64);
    elapsed
}

const NOT_QUEUED: u8 = 0;
const EARLY: u8 = 1;
const PREFETCH: u8 = 2;
const REQUESTED: u8 = 3;
const MAKING: u8 = 4;

/// How many workers may make pipelines at once that are known to take long
/// and that no draw has asked for: a quarter of them. On a fresh cache (a
/// change of the translator or the driver) the early list begins with
/// programs that take tens of seconds each: all 16 workers were in them
/// through the whole of the title's loading, 97 pipelines made in 20 s, and
/// the first minute and a half of the world ran at 0.5 to 1.6 s a frame,
/// dropping up to 2,900 draws a frame (run shaders-1).
/// `VICTORY_PIPELINE_SLOW=0`: in the order the title creates them, as before.
fn slow_limit() -> usize {
    static LIMIT: OnceLock<usize> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        if std::env::var_os("VICTORY_PIPELINE_SLOW").is_some_and(|v| v == "0") {
            usize::MAX
        } else {
            (worker_count(None, std::thread::available_parallelism().map_or(2, |n| n.get())) / 4).max(1)
        }
    })
}

struct Queue {
    /// Requested passes over the screen: before all others, and the only ones
    /// [`SCREEN_WORKERS`] take.
    screen: VecDeque<Arc<Pending>>,
    /// Recipes selected from actual stalls; speculative until a draw promotes one.
    prefetch: VecDeque<Arc<Pending>>,
    early: VecDeque<Arc<Pending>>,
    /// Those of the early ones known to take long, and how many of them are
    /// being made ([`slow_limit`]).
    slow: VecDeque<Arc<Pending>>,
    slow_now: usize,
    requested: VecDeque<Arc<Pending>>,
}

impl Queue {
    const fn new() -> Self {
        Self {
            screen: VecDeque::new(),
            prefetch: VecDeque::new(),
            early: VecDeque::new(),
            slow: VecDeque::new(),
            slow_now: 0,
            requested: VecDeque::new(),
        }
    }

    /// Queues an unrequested pipeline or promotes one queued at creation.
    /// Returns whether it is new to the queue, or `None` if nothing changed.
    fn push(&mut self, p: &Arc<Pending>, priority: u8) -> Option<bool> {
        let slow = priority == EARLY && slow_limit() != usize::MAX && super::library::slow(&p.key);
        self.push_as(p, priority, slow)
    }

    fn push_as(&mut self, p: &Arc<Pending>, priority: u8, slow: bool) -> Option<bool> {
        let prev = p.queue_state.load(Ordering::Relaxed);
        if prev >= priority {
            return None;
        }
        p.queue_state.store(priority, Ordering::Relaxed);
        if priority == REQUESTED && p.screen && screens_first() {
            self.screen.push_back(p.clone());
        } else if priority == REQUESTED {
            self.requested.push_back(p.clone());
        } else if priority == PREFETCH {
            self.prefetch.push_back(p.clone());
        } else if slow {
            self.slow.push_back(p.clone());
        } else {
            self.early.push_back(p.clone());
        }
        Some(prev == NOT_QUEUED)
    }

    fn pop(&mut self, screens_only: bool, slow_limit: usize) -> Option<Arc<Pending>> {
        // Promotions leave an old entry in its deque. Only its current priority can claim it.
        let take = |list: &mut VecDeque<Arc<Pending>>, priority| {
            std::iter::from_fn(|| list.pop_front()).find(|p| p.queue_state.load(Ordering::Relaxed) == priority)
        };
        let mut take_limited = |list: &mut VecDeque<Arc<Pending>>, priority, limit| {
            if self.slow_now >= limit { return None; }
            let p = take(list, priority)?;
            p.was_slow.store(true, Ordering::Relaxed);
            self.slow_now += 1;
            Some(p)
        };
        let p = if let Some(screen) = self.screen.pop_front() {
            screen
        } else if screens_only {
            return None;
        } else {
            self.requested.pop_front()
                // Keep room for work first encountered during play, including on a fresh driver cache.
                .or_else(|| take_limited(&mut self.prefetch, PREFETCH, slow_limit.min(2)))
                .or_else(|| take(&mut self.early, EARLY))
                .or_else(|| take_limited(&mut self.slow, EARLY, slow_limit))?
        };
        p.queue_state.store(MAKING, Ordering::Relaxed);
        Some(p)
    }
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());
static AVAILABLE: Condvar = Condvar::new();

/// Start or promote work for a draw without waiting behind the entire early
/// list. Queue changes and worker claims happen under the same lock.
fn start(p: &Arc<Pending>, priority: u8) {
    if p.queue_state.load(Ordering::Relaxed) >= priority {
        return;
    }
    if !workers() {
        if p.queue_state.swap(MAKING, Ordering::Relaxed) == NOT_QUEUED {
            p.make();
        }
        return;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(new) = queue.push(p, priority) {
        if new {
            PEAK.fetch_max(WAITING.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
        }
        // (One woken could be a worker that takes passes over the screen
        // alone: it would leave the pipeline to nobody.)
        AVAILABLE.notify_all();
    }
}

/// Workers that make passes over the screen alone, besides the others.
const SCREEN_WORKERS: usize = 2;

fn next(screens_only: bool) -> Arc<Pending> {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(p) = queue.pop(screens_only, slow_limit()) {
            return p;
        }
        queue = AVAILABLE.wait(queue).unwrap_or_else(|e| e.into_inner());
    }
}

/// How many workers make pipelines: `asked` (`VICTORY_PIPELINE_WORKERS`, 1 to
/// 64), else two thirds of the logical processors, 2 to 16. They run below the
/// title's own threads, and a cold cache queues hundreds at once.
fn worker_count(asked: Option<usize>, processors: usize) -> usize {
    worker_count_for(asked, processors, false)
}

fn worker_count_for(asked: Option<usize>, processors: usize, limited_ram: bool) -> usize {
    match asked {
        Some(n) => n.clamp(1, 64),
        None if limited_ram => (processors * 3 / 4).clamp(2, 8),
        None => (processors * 2 / 3).clamp(2, 16),
    }
}

/// Starts the workers ([`worker_count`]) on first use.
fn workers() -> bool {
    static RUNNING: OnceLock<bool> = OnceLock::new();
    *RUNNING.get_or_init(|| {
        let mut running = false;
        let workers = worker_count_for(
            std::env::var("VICTORY_PIPELINE_WORKERS")
                .ok()
                .and_then(|v| v.trim().parse().ok()),
            std::thread::available_parallelism().map_or(2, |n| n.get()),
            crate::residency::limited_host_ram(),
        );
        tracing::info!(workers, "pipeline workers");
        let screens = if screens_first() { SCREEN_WORKERS } else { 0 };
        for i in 0..workers + screens {
            let screens_only = i >= workers;
            let spawned = std::thread::Builder::new()
                .name(format!("victory-pipelines-{i}"))
                .spawn(move || {
                    // Below the title's own threads (loading, recording),
                    // and the streaming one, which is below normal itself
                    // (`VICTORY_PIPELINE_LOWEST=0`: level with it, as before).
                    let lowest = !screens_only && std::env::var_os("VICTORY_PIPELINE_LOWEST").is_none_or(|v| v != "0");
                    // SAFETY: a plain call on our own thread.
                    unsafe {
                        use windows::Win32::System::Threading::*;
                        let priority = if lowest { THREAD_PRIORITY_LOWEST } else { THREAD_PRIORITY_BELOW_NORMAL };
                        let _ = SetThreadPriority(GetCurrentThread(), priority);
                    }
                    loop {
                        let p = next(screens_only);
                        p.make();
                        if p.was_slow.load(Ordering::Relaxed) {
                            let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
                            queue.slow_now -= 1;
                            AVAILABLE.notify_all();
                        }
                        if WAITING.fetch_sub(1, Ordering::Relaxed) == 1 {
                            drained();
                        } else {
                            super::library::save(false);
                        }
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "no pipeline worker");
            } else {
                running = true;
            }
        }
        running
    })
}

/// The most pipelines waiting at once since the workers last ran out.
static PEAK: AtomicU64 = AtomicU64::new(0);

/// The workers ran out of work: logged after a batch of 10 or more, and
/// the cache saved (at most every 20 s).
fn drained() {
    use super::library::{EARLY, LOADED, MADE};
    if PEAK.swap(0, Ordering::Relaxed) >= 10 {
        tracing::info!(
            made = MADE.load(Ordering::Relaxed),
            loaded = LOADED.load(Ordering::Relaxed),
            started_early = EARLY.load(Ordering::Relaxed),
            "host pipelines all made"
        );
    }
    super::library::save(false);
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn gameplay_reservations_follow_presents_and_ignore_late_refunds() {
        let mut w = WorldWindow::default();
        let budget = Duration::from_millis(8);
        assert!(w.reserve(budget).is_none());
        w.presented(301);
        let (first, a) = w.reserve(budget).unwrap();
        assert_eq!(a, budget);
        assert_eq!(w.reserve(budget), Some((first, Duration::ZERO)));
        w.refund(first, Duration::from_millis(3));
        assert_eq!(w.reserve(budget), Some((first, Duration::from_millis(3))));
        w.presented(0);
        assert_eq!(w.reserve(budget), Some((first + 1, budget)));
        w.refund(first, budget);
        assert_eq!(w.reserve(budget), Some((first + 1, Duration::ZERO)));
        w.presented(0);
        w.presented(0);
        assert!(w.reserve(budget).is_none());
    }

    #[test]
    fn two_title_tokens_in_one_present_cannot_wait_twice_on_a_cold_pipeline() {
        let window = Mutex::new(WorldWindow::default());
        window.lock().unwrap().presented(4500);
        let a = Pending::new(Vec::new(), None);
        let b = Pending::new(Vec::new(), None);
        let budget = Duration::from_millis(8);
        let t = Instant::now();
        assert!(wait_in_world(&a, 15970, &window, budget));
        let first = t.elapsed();
        let t = Instant::now();
        assert!(wait_in_world(&a, 15971, &window, budget));
        assert!(wait_in_world(&b, 15971, &window, budget));
        let second = t.elapsed();
        assert!(a.deferred.get().is_some() && b.deferred.get().is_some());
        assert_eq!(window.lock().unwrap().spent, budget);
        window.lock().unwrap().presented(4500);
        assert!(wait_in_world(&a, 15972, &window, budget));
        assert_eq!(window.lock().unwrap().spent, Duration::ZERO);
        assert!(first >= budget);
        eprintln!("cold PSO, two title tokens in one source present: first {first:?}, repeat and second PSO {second:?}");
    }

    /// Exercise a completed native object supplied by the private RTX fixture.
    /// The title worker is already occupied and never publishes the title's own copy.
    pub(in crate::pipeline) fn preload_wakes_a_draw(native: &HostPipeline) {
        let prior: &'static Pending = Box::leak(Box::new(Pending::new(Vec::new(), None)));
        let title = Arc::new(Pending::new(Vec::new(), None));
        assert!(title.prepared.set(Some(prior)).is_ok());
        title.queue_state.store(MAKING, Ordering::Relaxed);
        let pipeline = native.clone();
        let gate = std::sync::Barrier::new(2);
        let elapsed = std::thread::scope(|threads| {
            threads.spawn(|| {
                gate.wait();
                std::thread::sleep(Duration::from_millis(30));
                prior.make_with(|| Some(pipeline));
            });
            gate.wait();
            let began = Instant::now();
            let drawn = ready(&title).expect("the canonical completion must wake this draw");
            assert!(std::ptr::eq(drawn, prior.made.get().unwrap().as_ref().unwrap()));
            assert!(title.made.get().is_none());
            began.elapsed()
        });
        assert!(elapsed < wait_budget().saturating_sub(Duration::from_millis(50)), "a completed preload consumed the frame budget: {elapsed:?}");
        eprintln!("native preload wake: {:.1} ms; frame budget: {} ms", elapsed.as_secs_f64()*1000.0, wait_budget().as_millis());
    }

    pub(in crate::pipeline) fn cold_draw_uses_native_after_budget(cold: Arc<Pending>, native: &HostPipeline) {
        assert_eq!(world_budget(), Some(Duration::from_millis(8)));
        assert!(!cold.screen);
        // Force the real captured recipe to arrive cold. Hold the worker until after both requests.
        assert!(cold.prepared.set(None).is_ok());
        cold.queue_state.store(MAKING, Ordering::Relaxed);
        source_present(4500);
        let began = Instant::now();
        assert!(ready(&cold).is_none());
        let first = began.elapsed();
        let repeat = Instant::now();
        wait(&cold, crate::frame::current().wrapping_add(1));
        let second = repeat.elapsed();
        assert!(cold.deferred.get().is_some() && first + second < Duration::from_millis(150));
        cold.make_with(|| Some(native.clone()));
        let got = ready(&cold).expect("the next draw must bind the completed PSO");
        assert!(std::ptr::eq(got, cold.made.get().unwrap().as_ref().unwrap()));
        eprintln!("native deferred PSO {}: first {first:?}, next title token {second:?}; later draw bound the completed pipeline", cold.key());
        for _ in 0..3 { source_present(0); }
    }

    #[test]
    fn worker_count_follows_the_processors_and_the_switch() {
        assert_eq!(worker_count(None, 1), 2);
        assert_eq!(worker_count(None, 24), 16);
        assert_eq!(worker_count(None, 64), 16);
        assert_eq!(worker_count(Some(0), 24), 1);
        assert_eq!(worker_count(Some(20), 24), 20);
        assert_eq!(worker_count_for(None, 8, true), 6);
        assert_eq!(worker_count_for(None, 16, true), 8);
        assert_eq!(worker_count_for(None, 24, true), 8);
        assert_eq!(worker_count_for(Some(12), 8, true), 12);
    }

    /// A first use queues the pipeline and, within the budget, gets the
    /// worker's answer (here: no host pipeline for no shaders).
    #[test]
    fn first_use_is_made_by_a_worker() {
        let p = Arc::new(Pending::new(Vec::new(), None));
        assert!(ready(&p).is_none());
        assert_ne!(p.queue_state.load(Ordering::Relaxed), NOT_QUEUED);
        let started = Instant::now();
        while p.made.get().is_none() && started.elapsed() < Duration::from_secs(10) {
            std::thread::yield_now();
        }
        assert!(matches!(p.made.get(), Some(None)));
    }

    /// A panic inside a build must not take the worker thread with it, nor
    /// leave the queue entry open for ever.
    #[test]
    fn a_panicking_pipeline_is_refused_and_the_worker_continues() {
        let bad = Arc::new(Pending::new(Vec::new(), None));
        let good = Arc::new(Pending::new(Vec::new(), None));
        let failed = bad.clone();
        let next = good.clone();
        let worker = std::thread::spawn(move || {
            failed.make_with(|| panic!("synthetic pipeline build panic"));
            next.make_with(|| None);
        });

        worker.join().expect("the pipeline worker should survive");
        assert!(matches!(bad.made.get(), Some(None)));
        assert!(matches!(good.made.get(), Some(None)));

        bad.make_with(|| panic!("the refused pipeline should stay complete"));
        assert!(matches!(bad.made.get(), Some(None)));
    }

    /// A pipeline left out on purpose (a ray-tracing resolve without the structure builder)
    /// is never queued, so never made: it is counted as left out, and named so, not as
    /// "being made" (some 630 indirect dispatches a frame were, in every gameplay frame).
    #[test]
    fn pipelines_left_out_are_counted_and_never_queued() {
        let mut p = Pending::new(Vec::new(), None);
        p.left_out = Some("shades ray-tracing hits without BVH, left out");
        let p = Arc::new(p);
        let before = LEFT_OUT.load(Ordering::Relaxed);
        assert!(ready(&p).is_none());
        assert!(ready(&p).is_none());
        assert!(!now(&p));
        assert_eq!(p.queue_state.load(Ordering::Relaxed), NOT_QUEUED);
        assert!(p.made.get().is_none());
        assert!(LEFT_OUT.load(Ordering::Relaxed) >= before + 2);
        #[cfg(feature = "diagnostics")]
        assert_eq!(
            missing(&p).as_deref(),
            Some("left out on purpose: shades ray-tracing hits without BVH, left out")
        );
    }

    #[test]
    fn pending_pipeline_is_recorded_for_the_next_launch() {
        let mut p = Pending::new(Vec::new(), None);
        p.key = "pending-pipeline-test".to_owned();
        // Simulate a worker that has taken the job but cannot finish it yet.
        p.queue_state.store(MAKING, Ordering::Relaxed);
        let p = Arc::new(p);

        assert!(!super::super::library::wanted_early(&p.key));
        assert!(ready(&p).is_none());
        assert!(p.made.get().is_none());
        assert!(super::super::library::wanted_early(&p.key));
    }

    #[test]
    fn draws_promote_early_pipelines_without_claiming_them_twice() {
        let earlier = Arc::new(Pending::new(Vec::new(), None));
        let promoted = Arc::new(Pending::new(Vec::new(), None));
        let requested = Arc::new(Pending::new(Vec::new(), None));
        let mut queue = Queue::new();

        assert_eq!(queue.push(&earlier, EARLY), Some(true));
        assert_eq!(queue.push(&promoted, EARLY), Some(true));
        assert_eq!(queue.push(&requested, REQUESTED), Some(true));
        assert_eq!(queue.push(&promoted, REQUESTED), Some(false));
        assert_eq!(queue.push(&promoted, REQUESTED), None);

        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &requested));
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &promoted));
        assert_eq!(queue.push(&promoted, REQUESTED), None);
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &earlier));
        assert!(queue.pop(false, 1).is_none());
    }

    #[test]
    fn a_draw_then_a_selected_recipe_go_before_background_work_without_exhausting_workers() {
        let mut queue = Queue::new();
        let background_slow = Arc::new(Pending::new(Vec::new(), None));
        let ordinary = Arc::new(Pending::new(Vec::new(), None));
        let selected = Arc::new(Pending::new(Vec::new(), None));
        let next_selected = Arc::new(Pending::new(Vec::new(), None));
        let demanded = Arc::new(Pending::new(Vec::new(), None));
        assert_eq!(queue.push_as(&background_slow, EARLY, true), Some(true));
        assert_eq!(queue.push_as(&ordinary, EARLY, false), Some(true));
        for p in [&selected, &next_selected, &demanded] {
            assert_eq!(queue.push_as(p, PREFETCH, true), Some(true));
        }
        assert_eq!(queue.push_as(&demanded, REQUESTED, true), Some(false));
        assert!(queue.pop(true, 1).is_none());
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &demanded));
        assert_eq!(queue.slow_now, 0);
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &selected));
        assert!(selected.was_slow.load(Ordering::Relaxed));
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &ordinary));
        assert!(queue.pop(false, 1).is_none());
        queue.slow_now -= 1;
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &next_selected));
        queue.slow_now -= 1;
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &background_slow));
        queue.slow_now -= 1;
        assert!(queue.pop(false, 1).is_none());
    }

    #[test]
    fn selected_work_stays_bounded_even_if_the_ordinary_slow_limit_is_disabled() {
        let mut q = Queue::new();
        for _ in 0..3 {
            q.push_as(&Arc::new(Pending::new(Vec::new(), None)), PREFETCH, false);
        }
        assert!(q.pop(false, usize::MAX).is_some());
        assert!(q.pop(false, usize::MAX).is_some());
        assert!(q.pop(false, usize::MAX).is_none());
        let draw = Arc::new(Pending::new(Vec::new(), None));
        q.push_as(&draw, REQUESTED, false);
        assert!(Arc::ptr_eq(&q.pop(false, usize::MAX).unwrap(), &draw));
    }

    #[test]
    fn pipelines_known_to_take_long_leave_workers_for_the_others() {
        let new = || Arc::new(Pending::new(Vec::new(), None));
        let (long, longer, asked, quick) = (new(), new(), new(), new());
        let mut queue = Queue::new();
        for p in [&long, &longer, &asked] {
            assert_eq!(queue.push_as(p, EARLY, true), Some(true));
        }
        assert_eq!(queue.push_as(&quick, EARLY, false), Some(true));
        // The quick one first, then one long one at a time; one a draw asks
        // for waits for nobody.
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &quick));
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &long));
        assert!(queue.pop(false, 1).is_none());
        assert_eq!(queue.push_as(&asked, REQUESTED, true), Some(false));
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &asked));
        assert!(!asked.was_slow.load(Ordering::Relaxed));
        assert!(queue.pop(false, 1).is_none());
        queue.slow_now -= 1;
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &longer));
        assert!(queue.pop(false, 1).is_none());
    }

    /// Passes over the screen go before all others, and workers of their own
    /// take nothing else.
    #[test]
    fn passes_over_the_screen_go_first() {
        let of = |screen| {
            let mut p = Pending::new(Vec::new(), None);
            p.screen = screen;
            Arc::new(p)
        };
        let (world, screen) = (of(false), of(true));
        let mut queue = Queue::new();
        assert_eq!(queue.push(&world, REQUESTED), Some(true));
        assert_eq!(queue.push(&screen, REQUESTED), Some(true));
        assert!(Arc::ptr_eq(&queue.pop(true, 1).unwrap(), &screen));
        assert!(queue.pop(true, 1).is_none());
        assert!(Arc::ptr_eq(&queue.pop(false, 1).unwrap(), &world));
    }
}
