//! `VICTORY_PROFILE=<threads>`: a sampling profile of our own threads, in any
//! build. `<threads>` are names after `victory-` (`submit,wide,under`), or
//! `all` for every thread of the process. From `VICTORY_PROFILE_AT` seconds
//! after the first frame (90) and for `VICTORY_PROFILE_SECS` seconds (30), a
//! thousand times a second each such thread is stopped, its stack unwound
//! (by the unwind tables of its modules, nothing allocated or locked while it
//! is stopped) and let go. Then the addresses are named (dbghelp, with the
//! program's PDB beside it) and `VICTORY_PROFILE_FILE` (else
//! `victory-profile-<pid>.txt`) gets, per kind of thread, the functions it
//! was in itself and the functions it was under, the most first.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

const DEPTH: usize = 40;

/// Called with every frame-rate line: starts the sampler once.
pub(crate) fn tick() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    let Some(names) = std::env::var("VICTORY_PROFILE").ok().filter(|v| !v.trim().is_empty()) else {
        return;
    };
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let number = |name: &str, or: f64| std::env::var(name).ok().and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(or);
    let at = number("VICTORY_PROFILE_AT", 90.0);
    let secs = number("VICTORY_PROFILE_SECS", 30.0).clamp(1.0, 600.0);
    let file = std::env::var_os("VICTORY_PROFILE_FILE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| format!("victory-profile-{}.txt", std::process::id()).into());
    let wanted: Vec<String> = names.split(',').map(|n| n.trim().to_ascii_lowercase()).filter(|n| !n.is_empty()).collect();
    tracing::info!(threads = %names, at, secs, file = %file.display(), "a profile of our threads will be taken (VICTORY_PROFILE)");
    let _ = std::thread::Builder::new().name("victory-profiler".into()).spawn(move || run(&wanted, at, secs, &file));
}

/// A thread being sampled.
struct Target {
    id: u32,
    handle: *mut std::ffi::c_void,
    kind: String,
}

/// The kind of a thread by its name: `victory-wide-3` is `victory-wide`.
fn kind_of(name: &str) -> String {
    name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches(['-', ' ', '#']).to_string()
}

fn threads(wanted: &[String], own: u32) -> Vec<(u32, String)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetThreadDescription, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
    let mut out = Vec::new();
    let all = wanted.iter().any(|w| w == "all");
    // SAFETY: plain queries on this process's threads; every handle and
    // string is let go.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let pid = GetCurrentProcessId();
        let mut entry: THREADENTRY32 = std::mem::zeroed();
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(snap, &mut entry) != 0;
        while more {
            if entry.th32OwnerProcessID == pid && entry.th32ThreadID != own {
                let h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, entry.th32ThreadID);
                if !h.is_null() {
                    let mut text: *mut u16 = std::ptr::null_mut();
                    let mut name = String::new();
                    if GetThreadDescription(h, &mut text) >= 0 && !text.is_null() {
                        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
                        name = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
                        LocalFree(text.cast());
                    }
                    CloseHandle(h);
                    let lower = name.to_ascii_lowercase();
                    let picked = all || wanted.iter().any(|w| lower.starts_with(&format!("victory-{w}")) || lower == *w);
                    if picked {
                        let kind = if name.is_empty() { "unnamed".to_string() } else { kind_of(&name) };
                        out.push((entry.th32ThreadID, kind));
                    }
                }
            }
            more = Thread32Next(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
    }
    out
}

/// One stopped thread's stack, innermost first; zeros past its end.
///
/// # Safety
/// `handle` is a thread of this process other than this one, opened for
/// suspending and its context. Nothing here allocates or takes a lock while
/// it is stopped.
unsafe fn sample(handle: *mut std::ffi::c_void, out: &mut [u64; DEPTH]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        CONTEXT, CONTEXT_FULL_AMD64, GetThreadContext, RtlLookupFunctionEntry, RtlVirtualUnwind, UNW_FLAG_NHANDLER,
    };
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualQuery};
    use windows_sys::Win32::System::Threading::{ResumeThread, SuspendThread};
    #[repr(C, align(16))]
    struct Aligned(CONTEXT);
    *out = [0; DEPTH];
    // SAFETY: as the caller says.
    unsafe {
        let mut c = Aligned(std::mem::zeroed());
        c.0.ContextFlags = CONTEXT_FULL_AMD64;
        if SuspendThread(handle) == u32::MAX {
            return false;
        }
        if GetThreadContext(handle, &mut c.0) == 0 {
            ResumeThread(handle);
            return false;
        }
        // The stack's committed pages: no read leaves them.
        let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        let ok = VirtualQuery(c.0.Rsp as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) != 0 && info.State == MEM_COMMIT;
        let (low, high) = (info.BaseAddress as u64, info.BaseAddress as u64 + info.RegionSize as u64);
        let mut ctx = c.0;
        out[0] = ctx.Rip;
        if ok {
            for i in 1..DEPTH {
                let mut base = 0u64;
                let entry = RtlLookupFunctionEntry(ctx.Rip, &mut base, std::ptr::null_mut());
                if entry.is_null() {
                    // A leaf: its return address is on top of the stack.
                    // (Only trusted for the innermost frame.)
                    if i != 1 || ctx.Rsp < low || ctx.Rsp + 8 > high {
                        break;
                    }
                    ctx.Rip = (ctx.Rsp as *const u64).read();
                    ctx.Rsp += 8;
                } else {
                    let mut data = std::ptr::null_mut();
                    let mut frame = 0u64;
                    RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, ctx.Rip, entry, &mut ctx, &mut data, &mut frame, std::ptr::null_mut());
                }
                if ctx.Rip == 0 || ctx.Rsp < low || ctx.Rsp > high {
                    break;
                }
                out[i] = ctx.Rip;
            }
        }
        ResumeThread(handle);
    }
    true
}

fn run(wanted: &[String], at: f64, secs: f64, file: &std::path::Path) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetCurrentThreadId, OpenThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME};
    std::thread::sleep(std::time::Duration::from_secs_f64(at));
    // SAFETY: plain query.
    let own = unsafe { GetCurrentThreadId() };
    let mut targets: Vec<Target> = Vec::new();
    // Made ahead: nothing grows while a thread is stopped.
    let room = (secs * 1100.0) as usize * 16;
    let mut stacks: Vec<(u16, [u64; DEPTH])> = Vec::with_capacity(room);
    let mut kinds: Vec<String> = Vec::new();
    let began = std::time::Instant::now();
    let mut looked = std::time::Instant::now() - std::time::Duration::from_secs(10);
    tracing::info!("the profile begins (VICTORY_PROFILE)");
    while began.elapsed().as_secs_f64() < secs {
        if looked.elapsed() >= std::time::Duration::from_secs(1) {
            looked = std::time::Instant::now();
            for (id, kind) in threads(wanted, own) {
                if targets.iter().any(|t| t.id == id) {
                    continue;
                }
                // SAFETY: a thread of this process.
                let handle = unsafe { OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, id) };
                if !handle.is_null() {
                    if !kinds.contains(&kind) {
                        kinds.push(kind.clone());
                    }
                    targets.push(Target { id, handle, kind });
                }
            }
        }
        for t in &targets {
            if stacks.len() == stacks.capacity() {
                break;
            }
            let mut frames = [0u64; DEPTH];
            // SAFETY: opened above for this; another thread than this one.
            if unsafe { sample(t.handle, &mut frames) } {
                let kind = kinds.iter().position(|k| *k == t.kind).unwrap_or(0) as u16;
                stacks.push((kind, frames));
            }
        }
        std::thread::sleep(std::time::Duration::from_micros(900));
    }
    let threads_of: HashMap<String, usize> =
        kinds.iter().map(|k| (k.clone(), targets.iter().filter(|t| t.kind == *k).count())).collect();
    for t in &targets {
        // SAFETY: opened above.
        unsafe { CloseHandle(t.handle) };
    }
    tracing::info!(samples = stacks.len(), "the profile ends; naming its addresses (VICTORY_PROFILE)");
    write(file, &kinds, &threads_of, &stacks, began.elapsed().as_secs_f64());
}

fn write(file: &std::path::Path, kinds: &[String], threads_of: &HashMap<String, usize>, stacks: &[(u16, [u64; DEPTH])], secs: f64) {
    let mut names = Names::new();
    let mut out = String::new();
    out.push_str(&format!(
        "VICTORY_PROFILE: {} samples over {secs:.1} s, about 1000 a second per thread. self: the function the thread was in; \
         under: functions on its stack (each once per sample).\n",
        stacks.len()
    ));
    for (k, kind) in kinds.iter().enumerate() {
        let mine: Vec<&[u64; DEPTH]> = stacks.iter().filter(|s| s.0 as usize == k).map(|s| &s.1).collect();
        if mine.is_empty() {
            continue;
        }
        let n = mine.len() as f64;
        let mut own: HashMap<String, u64> = HashMap::new();
        let mut under: HashMap<String, u64> = HashMap::new();
        let mut paths: HashMap<String, u64> = HashMap::new();
        let mut calls: HashMap<String, u64> = HashMap::new();
        for s in &mine {
            let frames: Vec<String> = s.iter().take_while(|a| **a != 0).enumerate().map(|(i, &a)| names.of(a as usize, i > 0)).collect();
            if let Some(first) = frames.first() {
                *own.entry(first.clone()).or_default() += 1;
            }
            let mut seen = std::collections::HashSet::new();
            for f in &frames {
                if seen.insert(f.as_str()) {
                    *under.entry(f.clone()).or_default() += 1;
                }
            }
            // The innermost three of ours, for where the time goes.
            let ours: Vec<&str> = frames.iter().map(String::as_str).filter(|f| f.contains("victory")).take(3).collect();
            *paths.entry(ours.join(" < ")).or_default() += 1;
            // The innermost frame of ours, at its line, and what it called.
            if let Some(j) = frames.iter().position(|f| f.starts_with("victory_")) {
                let callee = if j == 0 { "(itself)".to_string() } else { frames[j - 1].clone() };
                let line = names.line(s[j] as usize, j > 0);
                *calls.entry(format!("{callee}  <-  {} @ {line}", frames[j])).or_default() += 1;
            }
        }
        out.push_str(&format!(
            "\n=== {kind}: {} threads, {} samples ({:.0} per thread per second)\n",
            threads_of.get(kind).copied().unwrap_or(0),
            mine.len(),
            n / secs / threads_of.get(kind).copied().unwrap_or(1).max(1) as f64
        ));
        let top = |map: HashMap<String, u64>, title: &str, many: usize, out: &mut String| {
            let mut v: Vec<(String, u64)> = map.into_iter().collect();
            v.sort_by_key(|e| std::cmp::Reverse(e.1));
            out.push_str(&format!("--- {title}\n"));
            for (name, c) in v.into_iter().take(many) {
                out.push_str(&format!("{:6.2}%  {name}\n", c as f64 * 100.0 / n));
            }
        };
        top(own, "self", 40, &mut out);
        top(under, "under", 60, &mut out);
        top(paths, "where (innermost three of ours)", 40, &mut out);
        top(calls, "calls (what the innermost function of ours called, at its line)", 60, &mut out);
    }
    if let Err(e) = std::fs::write(file, out) {
        tracing::warn!(error = %e, file = %file.display(), "the profile could not be written");
    } else {
        tracing::info!(file = %file.display(), "the profile is written (VICTORY_PROFILE)");
    }
}

/// Names of addresses: ours by the PDB beside the program, others by module
/// and offset.
struct Names {
    known: HashMap<(usize, bool), String>,
    symbols: Option<(unsafe extern "system" fn(*mut std::ffi::c_void, u64, *mut u64, *mut u8) -> i32, *mut std::ffi::c_void)>,
    /// `SymGetLineFromAddr64`.
    lines: Option<unsafe extern "system" fn(*mut std::ffi::c_void, u64, *mut u32, *mut u8) -> i32>,
}

impl Names {
    fn new() -> Names {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExA};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        type Initialize = unsafe extern "system" fn(*mut std::ffi::c_void, *const u16, i32) -> i32;
        type Options = unsafe extern "system" fn(u32) -> u32;
        // SAFETY: the system's own library and functions, by their names and
        // signatures.
        let symbols = unsafe {
            let module = LoadLibraryExA(c"dbghelp.dll".as_ptr().cast(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            (|| {
                if module.is_null() {
                    return None;
                }
                let options: Options = std::mem::transmute(GetProcAddress(module, c"SymSetOptions".as_ptr().cast())?);
                let initialize: Initialize = std::mem::transmute(GetProcAddress(module, c"SymInitializeW".as_ptr().cast())?);
                let from = std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    unsafe extern "system" fn(*mut std::ffi::c_void, u64, *mut u64, *mut u8) -> i32,
                >(GetProcAddress(module, c"SymFromAddr".as_ptr().cast())?);
                let lines = GetProcAddress(module, c"SymGetLineFromAddr64".as_ptr().cast()).map(|f| {
                    std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        unsafe extern "system" fn(*mut std::ffi::c_void, u64, *mut u32, *mut u8) -> i32,
                    >(f)
                });
                let process = GetCurrentProcess();
                // Undecorated names, lines, loaded when asked for, no dialogs.
                options(0x2 | 0x4 | 0x10 | 0x200);
                let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf())).unwrap_or_default();
                let beside: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(beside.as_os_str()).chain([0]).collect();
                initialize(process, beside.as_ptr(), 1);
                Some(((from, process), lines))
            })()
        };
        Names { known: HashMap::new(), symbols: symbols.map(|s| s.0), lines: symbols.and_then(|s| s.1) }
    }

    /// `file:line` of an address of ours (`back`: a return address).
    fn line(&mut self, address: usize, back: bool) -> String {
        let (Some(lines), Some((_, process))) = (self.lines, self.symbols) else {
            return "?".into();
        };
        let looked = if back { address - 1 } else { address };
        // `IMAGEHLP_LINE64`: size (4, then 4 of padding), key (8), line (4,
        // then 4), file name pointer (8), address (8).
        let mut info = [0u8; 40];
        let mut displacement = 0u32;
        // SAFETY: a structure of its size, its size field set.
        unsafe {
            info.as_mut_ptr().cast::<u32>().write_unaligned(40);
            if lines(process, looked as u64, &mut displacement, info.as_mut_ptr()) == 0 {
                return "?".into();
            }
            let line = info.as_ptr().add(16).cast::<u32>().read_unaligned();
            let file = info.as_ptr().add(24).cast::<*const std::ffi::c_char>().read_unaligned();
            let file = if file.is_null() { String::new() } else { std::ffi::CStr::from_ptr(file).to_string_lossy().into_owned() };
            let short = file.rsplit(['\\', '/']).take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/");
            format!("{short}:{line}")
        }
    }

    /// `back`: a return address (the call is the byte before it).
    fn of(&mut self, address: usize, back: bool) -> String {
        if let Some(n) = self.known.get(&(address, back)) {
            return n.clone();
        }
        let looked = if back { address - 1 } else { address };
        let name = self
            .symbols
            .and_then(|(from, process)| {
                const NAME: usize = 84;
                const ROOM: usize = 512;
                let mut info = [0u64; (NAME + ROOM) / 8 + 1];
                let at = info.as_mut_ptr().cast::<u8>();
                let mut off = 0u64;
                // SAFETY: a buffer of the structure's size and the name's.
                unsafe {
                    at.cast::<u32>().write(88);
                    at.add(80).cast::<u32>().write(ROOM as u32);
                    if from(process, looked as u64, &mut off, at) == 0 {
                        return None;
                    }
                    Some(std::ffi::CStr::from_ptr(at.add(NAME).cast()).to_string_lossy().into_owned())
                }
            })
            .unwrap_or_else(|| module_of(looked));
        self.known.insert((address, back), name.clone());
        name
    }
}

fn module_of(address: usize) -> String {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    let mut path = [0u16; 260];
    // SAFETY: an address, no name; plain queries.
    unsafe {
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if GetModuleHandleExW(flags, address as *const u16, &mut module) == 0 {
            return format!("?{address:#x}");
        }
        let len = GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) as usize;
        let path = String::from_utf16_lossy(&path[..len]);
        let file = path.rsplit('\\').next().unwrap_or("?").to_string();
        format!("{}+{:#x}", file, address - module as usize)
    }
}
