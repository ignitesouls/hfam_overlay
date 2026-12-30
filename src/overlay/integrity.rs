//! integrity.rs: light anticheat. Looks for signs of cheating while the game
//! runs and puts what it finds in the shared state; competition.rs sends it
//! to the website with the next progress upload. Organizers see it in the
//! Admin tab. The overlay never shows any of it to the player.
//!
//! What it checks:
//!   - The game's debug switches ("no death", "one shot", infinite stamina...)
//!     that practice tools and trainers turn on. The normal game never does.
//!     Same switches as speedfog-racing's cheat detection.
//!   - The game speed being changed while the overlay's own speed key is off.
//!   - A debugger attached to the game.
//!   - DLLs loaded into the game that aren't from Windows, the game folder or
//!     the seed (cheat tools by name; otherwise "unknown"). Overlays such as
//!     Steam, Discord, OBS and RTSS are noted as harmless, and so are
//!     antivirus programs and LiveSplit, if they're in their own folder.
//!   - Mod loaders in the game folder: files named after one of Windows' own
//!     DLLs, such as dinput8.dll.
//!   - Programs related to Elden Ring: cheat tools by name, and any program
//!     whose window title mentions Elden Ring (browsers, Discord, OBS,
//!     LiveSplit and Steam are ignored). Nothing else about the PC is sent.
//!   - Every file in the seed's package folder against the hashes Dionysus
//!     recorded in seed_data.bin (changed, missing or added files), once,
//!     when the game starts. The same for the `mods` folder, except that
//!     missing files are fine there: the website lets players leave them out.
//!   - Which mods me3 really loaded, whatever profile it was started with
//!     (me3_mods.rs).
//!
//! It's light on purpose: anything inside the game can be worked around by
//! a determined cheater. It catches the easy, opportunistic kind.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs,
    io::Read,
    mem::size_of,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard},
    thread,
    time::{Duration, Instant},
};

use eldenring::cs::WorldChrManDbgFlags;
use fromsoftware_shared::FromStatic;
use ring::digest::{Context, SHA256};
use serde::Serialize;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::{
            Debug::{CheckRemoteDebuggerPresent, IsDebuggerPresent},
            ToolHelp::{
                CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW,
                PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPMODULE,
                TH32CS_SNAPMODULE32, TH32CS_SNAPPROCESS,
            },
        },
        Threading::{
            GetCurrentProcess, GetCurrentProcessId, GetCurrentThread, SetThreadPriority,
            THREAD_PRIORITY_LOWEST,
        },
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    },
};

use crate::{
    debug_log,
    er::speed::try_get_game_speed,
    overlay::{
        data::SharedState,
        me3_mods::{Me3Report, Me3Watch},
    },
};

/// How often the debug switches and game speed are read.
const FAST_INTERVAL: Duration = Duration::from_millis(500);
/// How often loaded DLLs, other programs and debuggers are checked.
const SLOW_INTERVAL: Duration = Duration::from_secs(30);
/// The first slow check, a little after startup.
const FIRST_SLOW_CHECK: Duration = Duration::from_secs(5);
/// At most this many file paths per list are sent (the counts are always exact).
const MAX_PATHS: usize = 50;

/// The game's debug switches: one byte each from the start of
/// `WorldChrManDbgFlags` (fromsoftware-rs), non-zero = on. The same bytes
/// speedfog-racing watches (its offsets are one higher: it counts from the
/// byte before). Bytes not listed aren't cheats or aren't watched.
const DEBUG_FLAGS: &[(usize, &str)] = &[
    (0x0, "player_no_death"),
    (0x1, "torrent_no_death"),
    (0x2, "one_shot"),
    (0x3, "infinite_consumables"),
    (0x4, "infinite_stamina"),
    (0x5, "infinite_fp"),
    (0x6, "infinite_arrows"),
    (0x8, "hidden"),
    (0x9, "silent"),
    (0xA, "all_no_death"),
    (0xB, "all_no_damage"),
    (0xC, "all_no_hit"),
    (0xD, "all_no_attack"),
    (0xE, "all_no_move"),
    (0xF, "all_no_ai"),
    (0x11, "infinite_aow_fp"),
];
const DEBUG_FLAG_BYTES: usize = 0x12;

/// Parts of DLL names that belong to cheat tools (lower case).
const CHEAT_DLLS: &[&str] = &[
    "speedhack",  // Cheat Engine's speed hack
    "vehdebug",   // Cheat Engine's debugger
    "allochook",  // Cheat Engine
    "luaclient-", // Cheat Engine
    "winhook-",   // Cheat Engine
    "tarnishedtool",
    "practice_tool",
    "practice-tool",
    "erdebug",
    "eldenringdebug",
    "x64dbg",
    "scylla",
    "titanhide",
    "trainer",
    "wemod",
];

/// Parts of DLL names of harmless overlays and launchers (lower case).
const KNOWN_OVERLAY_DLLS: &[&str] = &[
    "gameoverlayrenderer", // Steam overlay
    "steamclient",
    "tier0_s",
    "vstdlib_s",
    "discordhook",      // Discord overlay
    "rtsshooks",        // RivaTuner / MSI Afterburner
    "graphics-hook",    // OBS game capture
    "ow-graphics-hook", // Overwolf
    "nvspcap",          // NVIDIA ShadowPlay
    "nvcamera",
    "medal",
    "fraps",
    "reshade",
    "specialk",
];

/// Harmless DLLs that other programs load into games: the exact name, and part
/// of the folder it belongs in (lower case; "" = any folder). The folder
/// matters: a cheat renamed to "mpoav.dll" is still "unknown" anywhere else.
const KNOWN_DLLS: &[(&str, &str)] = &[
    ("mpoav.dll", "\\windows defender\\"), // Microsoft Defender
    ("aswamsi.dll", "\\avast software\\"), // Avast antivirus
    ("aswhook.dll", "\\avast software\\"),
    ("aswamsi.dll", "\\avg\\"), // AVG antivirus, made by Avast
    ("aswhook.dll", "\\avg\\"),
    ("soulmods_x64.dll", ""), // SoulSplitter, LiveSplit's plugin for the in-game time
];

/// Windows' own DLLs that mod loaders are often named after. The game looks in
/// its own folder first, so a file with one of these names there is loaded
/// instead of the real one. Elden Ring doesn't come with any of them.
const LOADER_DLLS: &[&str] = &[
    "dinput8.dll",
    "version.dll",
    "winmm.dll",
    "winhttp.dll",
    "wininet.dll",
    "dsound.dll",
    "dxgi.dll",
    "d3d11.dll",
    "d3d12.dll",
    "xinput1_3.dll",
    "xinput1_4.dll",
    "xinput9_1_0.dll",
];

/// Parts of program names that are cheat or memory tools. Written in lower
/// case with no spaces, "-", "_" or "." because names are squashed the same
/// way before comparing: "Elden Ring Debug Tool.exe" becomes
/// "eldenringdebugtoolexe", which contains "eldenringdebugtool".
const CHEAT_PROGRAMS: &[&str] = &[
    "cheatengine",        // Cheat Engine.exe, cheatengine-x86_64.exe
    "ertool",             // anything with "ertool" in the name
    "tarnishedtool",      // TarnishedTool.exe
    "practicetool",       // jdsd_er_practice_tool.exe and other practice tools
    "erdebugtool",        // ER Debug Tool
    "eldenringdebugtool", // Elden Ring Debug Tool.exe
    "x64dbg",
    "x32dbg",
    "x96dbg",
    "ollydbg",
    "windbg",
    "dbgxshell",
    "wemod",
    "artmoney",
    "reclass",
    "processhacker",
    "systeminformer",
    "trainer",
];

/// Programs whose windows often mention Elden Ring for harmless reasons.
const IGNORED_PROGRAMS: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "arc.exe",
    "discord.exe",
    "obs64.exe",
    "obs32.exe",
    "streamlabs obs.exe",
    "twitchstudio.exe",
    "livesplit.exe",
    "steam.exe",
    "steamwebhelper.exe",
    "explorer.exe",
    "me3.exe",
    "me3-launcher.exe",
    "dionysus.exe",
];

/// What's been found so far. Findings only ever get added during a session.
/// Field names are what the website expects (absoloot__integrity_items).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct IntegrityReport {
    pub debug_flags: Vec<&'static str>,
    pub speed_changed: bool,
    pub debugger: bool,
    pub modules: Vec<Finding>,
    pub processes: Vec<Finding>,
    pub package: PackageReport,
    /// The `mods` folder (the winter look). `missing` is always empty here.
    pub mods: PackageReport,
    pub me3: Me3Report,
    /// "ok", "missing" or "unreadable".
    pub seed_data: &'static str,
}

/// A DLL or program, and why it was noted.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Finding {
    pub name: String,
    /// Modules: "cheat_tool", "unknown" or "known_overlay".
    /// Programs: "cheat_tool" or "mentions_elden_ring".
    pub kind: &'static str,
    /// Where a DLL that isn't known to be harmless is, so organizers can tell
    /// what it belongs to. The Windows user name is left out (see `shareable_folder`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// The package folder against Dionysus' hashes.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PackageReport {
    /// "pending" (still checking), "ok", "changed", "no_list" (seed_data.bin
    /// has no hashes) or "error" (no package folder).
    pub status: &'static str,
    pub changed: Vec<String>,
    pub missing: Vec<String>,
    pub added: Vec<String>,
    pub changed_count: usize,
    pub missing_count: usize,
    pub added_count: usize,
}

/// What the integrity checks need to know about this seed (from seed_file.rs).
pub struct SeedInfo {
    /// The seed's folder (the one holding the overlay folder).
    pub seed_dir: PathBuf,
    /// Package files and their SHA-256, relative to `package`, from seed_data.bin.
    pub package_files: BTreeMap<String, String>,
    /// The same for the `mods` folder.
    pub mod_files: BTreeMap<String, String>,
    /// Everything the seed's Mod Engine profile loads, relative to the seed
    /// folder, and the profile's SHA-256. Empty and None for older seeds.
    pub profile_paths: Vec<String>,
    pub profile_sha256: Option<String>,
    /// DLLs the seed ships, relative to the seed folder. Empty = not listed.
    pub dll_files: BTreeSet<String>,
    /// "ok", "missing" or "unreadable".
    pub seed_data: &'static str,
}

/// Starts the checks in the background. Runs until the game closes.
pub fn start(state: SharedState, seed: SeedInfo) {
    let not_checked_yet = |files: &BTreeMap<String, String>| PackageReport {
        status: if files.is_empty() {
            "no_list"
        } else {
            "pending"
        },
        ..Default::default()
    };
    let report = Arc::new(Mutex::new(IntegrityReport {
        seed_data: seed.seed_data,
        package: not_checked_yet(&seed.package_files),
        mods: not_checked_yet(&seed.mod_files),
        ..Default::default()
    }));
    publish(&state, &report);

    // Checking the files reads each one once, so it gets its own thread.
    if !seed.package_files.is_empty() || !seed.mod_files.is_empty() {
        let state = state.clone();
        let report = report.clone();
        let package_dir = seed.seed_dir.join("package");
        let mods_dir = seed.seed_dir.join("mods");
        let package_files = seed.package_files.clone();
        let mod_files = seed.mod_files.clone();
        let _ = thread::Builder::new()
            .name("hfam-integrity-files".to_string())
            .spawn(move || {
                lower_priority();
                let started = Instant::now();
                if !package_files.is_empty() {
                    let package = check_package(&package_dir, &package_files);
                    if let Ok(mut current) = report.lock() {
                        current.package = package;
                    }
                    publish(&state, &report);
                }
                if !mod_files.is_empty() {
                    let mods = check_mods(&mods_dir, &mod_files);
                    if let Ok(mut current) = report.lock() {
                        current.mods = mods;
                    }
                    publish(&state, &report);
                }
                debug_log!(
                    "[integrity] Files checked in {:.1} s",
                    started.elapsed().as_secs_f32()
                );
            });
    }

    let _ = thread::Builder::new()
        .name("hfam-integrity".to_string())
        .spawn(move || {
            lower_priority();
            let expected_dirs = expected_module_dirs(&seed.seed_dir);
            let mut me3 = Me3Watch::new(
                &seed.seed_dir,
                &seed.profile_paths,
                seed.profile_sha256.as_deref(),
            );
            let mut next_slow = Instant::now() + FIRST_SLOW_CHECK;
            let mut speed_off_normal_since: Option<Instant> = None;
            loop {
                let mut changed = false;
                {
                    let Ok(mut current) = report.lock() else {
                        return;
                    };

                    // Debug switches.
                    if let Some(bytes) = read_debug_flags() {
                        for &(offset, name) in DEBUG_FLAGS {
                            if bytes[offset] != 0 && !current.debug_flags.contains(&name) {
                                current.debug_flags.push(name);
                                changed = true;
                            }
                        }
                    }

                    // Game speed: only counts if it stays off 1x for a second
                    // while the overlay's own speed key is off.
                    let overlay_speed_on = read_unpoisoned(&state).overlay_speed_on;
                    let speed_changed = !overlay_speed_on
                        && try_get_game_speed().is_some_and(|speed| (speed - 1.0).abs() > 0.01);
                    if speed_changed {
                        let since = *speed_off_normal_since.get_or_insert_with(Instant::now);
                        if since.elapsed() >= Duration::from_secs(1) && !current.speed_changed {
                            current.speed_changed = true;
                            changed = true;
                        }
                    } else {
                        speed_off_normal_since = None;
                    }

                    if Instant::now() >= next_slow {
                        next_slow = Instant::now() + SLOW_INTERVAL;
                        if debugger_attached() && !current.debugger {
                            current.debugger = true;
                            changed = true;
                        }
                        for finding in loaded_modules().into_iter().filter_map(|path| {
                            classify_module(&path, &expected_dirs, &seed.seed_dir, &seed.dll_files)
                                .map(|kind| Finding {
                                    name: file_name(&path),
                                    kind,
                                    folder: (kind != "known_overlay")
                                        .then(|| shareable_folder(&path)),
                                })
                        }) {
                            if !current.modules.contains(&finding) {
                                current.modules.push(finding);
                                current.modules.sort();
                                changed = true;
                            }
                        }
                        let loaded_mods = me3.update();
                        if current.me3 != loaded_mods {
                            current.me3 = loaded_mods;
                            changed = true;
                        }
                        for finding in related_programs() {
                            if !current.processes.contains(&finding) {
                                current.processes.push(finding);
                                current.processes.sort();
                                changed = true;
                            }
                        }
                    }
                }
                if changed {
                    publish(&state, &report);
                }
                thread::sleep(FAST_INTERVAL);
            }
        });
}

// A panic elsewhere must not stop these checks: use the data anyway.
fn read_unpoisoned<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn write_unpoisoned<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Copies the report into the shared state, where the next upload picks it up.
fn publish(state: &SharedState, report: &Mutex<IntegrityReport>) {
    let Ok(report) = report.lock() else { return };
    let mut current = write_unpoisoned(state);
    if current.integrity != *report {
        current.integrity = report.clone();
        current.integrity_revision += 1;
    }
}

/// These checks never need to be quick: let the game have the CPU.
fn lower_priority() {
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
}

// ---------- Debug switches and debuggers ----------

fn read_debug_flags() -> Option<[u8; DEBUG_FLAG_BYTES]> {
    // A fixed place in the game's own memory, so it's always readable once
    // the game version is known. Read byte by byte: the game owns these.
    let base = WorldChrManDbgFlags::instance_ptr().ok()? as *const u8;
    if base.is_null() {
        return None;
    }
    let mut bytes = [0u8; DEBUG_FLAG_BYTES];
    for (offset, byte) in bytes.iter_mut().enumerate() {
        *byte = unsafe { std::ptr::read_volatile(base.add(offset)) };
    }
    Some(bytes)
}

fn debugger_attached() -> bool {
    let mut remote = 0;
    unsafe {
        IsDebuggerPresent() != 0
            || (CheckRemoteDebuggerPresent(GetCurrentProcess(), &mut remote) != 0 && remote != 0)
    }
}

// ---------- DLLs in the game ----------

/// Closes a Windows handle when it goes out of scope.
struct Snapshot(HANDLE);

impl Snapshot {
    fn new(flags: u32, process_id: u32) -> Option<Self> {
        let handle = unsafe { CreateToolhelp32Snapshot(flags, process_id) };
        (!handle.is_null() && handle != INVALID_HANDLE_VALUE).then_some(Self(handle))
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Text from a fixed-size Windows buffer, up to its first zero.
fn wide_to_string(wide: &[u16]) -> String {
    let end = wide
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(wide.len());
    OsString::from_wide(&wide[..end])
        .to_string_lossy()
        .into_owned()
}

/// Full paths of every DLL loaded into the game.
fn loaded_modules() -> Vec<String> {
    let process_id = unsafe { GetCurrentProcessId() };
    let Some(snapshot) = Snapshot::new(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, process_id) else {
        return Vec::new();
    };
    let mut entry = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut paths = Vec::new();
    if unsafe { Module32FirstW(snapshot.0, &mut entry) } == 0 {
        return paths;
    }
    loop {
        paths.push(wide_to_string(&entry.szExePath));
        if unsafe { Module32NextW(snapshot.0, &mut entry) } == 0 {
            return paths;
        }
    }
}

/// Folders whose DLLs are expected: Windows and the game's own folder.
/// Lower case, with a trailing backslash so "C:\Games" doesn't match "C:\GamesX".
fn expected_module_dirs(_seed_dir: &Path) -> Vec<String> {
    let mut dirs = Vec::new();
    for variable in ["SystemRoot", "windir"] {
        if let Ok(path) = std::env::var(variable) {
            dirs.push(dir_prefix(&path));
        }
    }
    if let Some(game_dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        dirs.push(dir_prefix(&game_dir.to_string_lossy()));
    }
    dirs.sort();
    dirs.dedup();
    dirs
}

fn dir_prefix(path: &str) -> String {
    let mut lower = path.to_lowercase().replace('/', "\\");
    if !lower.ends_with('\\') {
        lower.push('\\');
    }
    lower
}

fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

/// The folder a DLL is in, without the Windows user name:
/// "C:\Users\Ann\AppData\Local\Tool\x.dll" → "C:\Users\...\AppData\Local\Tool".
fn shareable_folder(path: &str) -> String {
    let mut parts: Vec<&str> = path.split(['\\', '/']).collect();
    parts.pop(); // the file name
    if let Some(users) = parts
        .iter()
        .position(|part| part.eq_ignore_ascii_case("users"))
        && let Some(user) = parts.get_mut(users + 1)
    {
        *user = "...";
    }
    parts.join("\\")
}

/// Why a loaded DLL is worth noting, or None if it's expected.
/// `expected_dirs`: Windows and the game folder. DLLs in the seed folder are
/// expected if seed_data.bin lists them (or lists none at all).
fn classify_module(
    path: &str,
    expected_dirs: &[String],
    seed_dir: &Path,
    dll_files: &BTreeSet<String>,
) -> Option<&'static str> {
    let lower = path.to_lowercase().replace('/', "\\");
    let name = lower.rsplit('\\').next().unwrap_or(&lower);
    // A cheat tool counts wherever it was loaded from.
    if CHEAT_DLLS.iter().any(|part| name.contains(part)) {
        return Some("cheat_tool");
    }
    if expected_dirs.iter().any(|dir| lower.starts_with(dir)) {
        // One of Windows' own names is only right in one of Windows' own folders.
        let from_windows = ["\\system32\\", "\\syswow64\\", "\\winsxs\\"]
            .iter()
            .any(|dir| lower.contains(dir));
        return (LOADER_DLLS.contains(&name) && !from_windows).then_some("unknown");
    }
    let seed_prefix = dir_prefix(&seed_dir.to_string_lossy());
    if let Some(relative) = lower.strip_prefix(&seed_prefix) {
        let relative = relative.replace('\\', "/");
        if dll_files.is_empty() || dll_files.contains(&relative) {
            return None;
        }
        return Some("unknown");
    }
    if KNOWN_OVERLAY_DLLS.iter().any(|part| name.contains(part))
        || KNOWN_DLLS
            .iter()
            .any(|(known, folder)| name == *known && lower.contains(folder))
    {
        return Some("known_overlay");
    }
    Some("unknown")
}

// ---------- Other programs ----------

/// Cheat tools by program name, and programs with a window that mentions
/// Elden Ring. Only these names are ever reported.
fn related_programs() -> Vec<Finding> {
    let own_id = unsafe { GetCurrentProcessId() };
    let names = running_programs();
    let mut found: BTreeSet<Finding> = BTreeSet::new();

    for name in names.values() {
        if is_cheat_program(name) {
            found.insert(Finding {
                name: name.clone(),
                kind: "cheat_tool",
                folder: None,
            });
        }
    }
    for (process_id, title) in window_titles() {
        if process_id == own_id || !mentions_elden_ring(&title) {
            continue;
        }
        let Some(name) = names.get(&process_id) else {
            continue;
        };
        if is_cheat_program(name) || IGNORED_PROGRAMS.contains(&name.to_lowercase().as_str()) {
            continue;
        }
        found.insert(Finding {
            name: name.clone(),
            kind: "mentions_elden_ring",
            folder: None,
        });
    }
    found.into_iter().collect()
}

fn is_cheat_program(name: &str) -> bool {
    // Lower case, then drop spaces, "-", "_" and "." so that
    // "Cheat Engine.exe", "cheat-engine" and "cheatengine" all look the same.
    let squashed: String = name
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '_' | '.'))
        .collect();
    CHEAT_PROGRAMS.iter().any(|part| squashed.contains(part))
}

fn mentions_elden_ring(title: &str) -> bool {
    let lower = title.to_lowercase();
    ["elden ring", "eldenring", "elden_ring"]
        .iter()
        .any(|text| lower.contains(text))
}

/// Process id → program file name, e.g. "cheatengine-x86_64.exe".
fn running_programs() -> BTreeMap<u32, String> {
    let mut names = BTreeMap::new();
    let Some(snapshot) = Snapshot::new(TH32CS_SNAPPROCESS, 0) else {
        return names;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snapshot.0, &mut entry) } == 0 {
        return names;
    }
    loop {
        names.insert(entry.th32ProcessID, wide_to_string(&entry.szExeFile));
        if unsafe { Process32NextW(snapshot.0, &mut entry) } == 0 {
            return names;
        }
    }
}

/// (process id, title) of every visible window with a title.
fn window_titles() -> Vec<(u32, String)> {
    unsafe extern "system" fn collect(window: *mut core::ffi::c_void, list: isize) -> i32 {
        unsafe {
            if IsWindowVisible(window) == 0 {
                return 1; // keep going
            }
            let mut buffer = [0u16; 256];
            let length = GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32);
            if length <= 0 {
                return 1;
            }
            let mut process_id = 0u32;
            GetWindowThreadProcessId(window, &mut process_id);
            let list = &mut *(list as *mut Vec<(u32, String)>);
            list.push((process_id, wide_to_string(&buffer[..length as usize])));
        }
        1
    }

    let mut list: Vec<(u32, String)> = Vec::new();
    unsafe {
        EnumWindows(Some(collect), &mut list as *mut Vec<(u32, String)> as isize);
    }
    list
}

// ---------- The package folder ----------

/// Compares every file under `package_dir` with Dionysus' hashes.
/// Paths are compared in lower case with "/" separators.
fn check_package(package_dir: &Path, expected: &BTreeMap<String, String>) -> PackageReport {
    if !package_dir.is_dir() {
        return PackageReport {
            status: "error",
            ..Default::default()
        };
    }
    let mut found = BTreeMap::new();
    collect_files(package_dir, package_dir, &mut found);

    let mut changed = Vec::new();
    let mut missing = Vec::new();
    for (relative, hash) in expected {
        match found.get(relative) {
            None => missing.push(relative.clone()),
            Some(path) => {
                if sha256_file(path).is_none_or(|actual| !actual.eq_ignore_ascii_case(hash)) {
                    changed.push(relative.clone());
                }
            }
        }
    }
    let added: Vec<String> = found
        .keys()
        .filter(|relative| !expected.contains_key(*relative))
        .cloned()
        .collect();
    package_report(changed, missing, added)
}

/// The same for the `mods` folder, except that files may be missing: players can
/// leave the winter look out on the website's Settings page, and without a file
/// the game uses its own.
fn check_mods(mods_dir: &Path, expected: &BTreeMap<String, String>) -> PackageReport {
    let mut found = BTreeMap::new();
    collect_files(mods_dir, mods_dir, &mut found);
    let present: BTreeMap<String, String> = expected
        .iter()
        .filter(|(path, _)| found.contains_key(*path))
        .map(|(path, hash)| (path.clone(), hash.clone()))
        .collect();
    if found.is_empty() {
        return package_report(Vec::new(), Vec::new(), Vec::new());
    }
    check_package(mods_dir, &present)
}

fn package_report(changed: Vec<String>, missing: Vec<String>, added: Vec<String>) -> PackageReport {
    let status = if changed.is_empty() && missing.is_empty() && added.is_empty() {
        "ok"
    } else {
        "changed"
    };
    PackageReport {
        status,
        changed_count: changed.len(),
        missing_count: missing.len(),
        added_count: added.len(),
        changed: changed.into_iter().take(MAX_PATHS).collect(),
        missing: missing.into_iter().take(MAX_PATHS).collect(),
        added: added.into_iter().take(MAX_PATHS).collect(),
    }
}

/// Every file under `dir`: lower-case path relative to `root` → full path.
fn collect_files(root: &Path, dir: &Path, found: &mut BTreeMap<String, PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, found);
        } else if let Ok(relative) = path.strip_prefix(root) {
            found.insert(normalize_relative(&relative.to_string_lossy()), path);
        }
    }
}

/// "Map\\M10.msb" → "map/m10.msb": how Dionysus' paths are compared.
pub fn normalize_relative(path: &str) -> String {
    path.trim_start_matches(['.', '/', '\\'])
        .replace('\\', "/")
        .to_lowercase()
}

/// The file's SHA-256 as lower-case hex, or None if it can't be read.
pub fn sha256_file(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut context = Context::new(&SHA256);
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        context.update(&buffer[..read]);
    }
    Some(
        context
            .finish()
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::{
        collections::{BTreeMap, BTreeSet},
        path::Path,
    };

    use super::{
        check_mods, check_package, classify_module, is_cheat_program, mentions_elden_ring,
        normalize_relative, sha256_file, shareable_folder,
    };

    fn dirs() -> Vec<String> {
        vec![
            "c:\\windows\\".to_string(),
            "c:\\games\\elden ring\\game\\".to_string(),
        ]
    }

    #[test]
    fn sorts_dlls() {
        let seed = Path::new("D:\\Seeds\\HFaM_1");
        let none = BTreeSet::new();
        // Windows and the game folder are expected.
        assert_eq!(
            classify_module("C:\\Windows\\System32\\kernel32.dll", &dirs(), seed, &none),
            None
        );
        assert_eq!(
            classify_module(
                "C:\\Games\\ELDEN RING\\Game\\steam_api64.dll",
                &dirs(),
                seed,
                &none
            ),
            None
        );
        // A cheat tool counts even from an expected folder.
        assert_eq!(
            classify_module(
                "C:\\Games\\ELDEN RING\\Game\\speedhack-x86_64.dll",
                &dirs(),
                seed,
                &none
            ),
            Some("cheat_tool")
        );
        // Harmless overlays are noted, others are unknown.
        assert_eq!(
            classify_module(
                "C:\\Program Files (x86)\\Steam\\GameOverlayRenderer64.dll",
                &dirs(),
                seed,
                &none
            ),
            Some("known_overlay")
        );
        assert_eq!(
            classify_module("C:\\Stuff\\mystery.dll", &dirs(), seed, &none),
            Some("unknown")
        );
        // Seed DLLs: expected when the seed lists none, or lists this one.
        assert_eq!(
            classify_module(
                "D:\\Seeds\\HFaM_1\\bin\\me3_mod_host.dll",
                &dirs(),
                seed,
                &none
            ),
            None
        );
        let listed: BTreeSet<String> = ["bin/me3_mod_host.dll".to_string()].into();
        assert_eq!(
            classify_module(
                "D:\\Seeds\\HFaM_1\\bin\\me3_mod_host.dll",
                &dirs(),
                seed,
                &listed
            ),
            None
        );
        assert_eq!(
            classify_module("D:\\Seeds\\HFaM_1\\extra\\new.dll", &dirs(), seed, &listed),
            Some("unknown")
        );
    }

    #[test]
    fn known_dlls_only_count_in_their_own_folder() {
        let seed = Path::new("D:\\Seeds\\HFaM_1");
        let kind = |path: &str| classify_module(path, &dirs(), seed, &BTreeSet::new());
        for path in [
            "C:\\ProgramData\\Microsoft\\Windows Defender\\Platform\\4.18\\MpOAV.dll",
            "C:\\Program Files\\Avast Software\\Avast\\aswAMSI.dll",
            "C:\\Program Files\\AVG\\Antivirus\\aswhook.dll",
            "C:\\LiveSplit\\Components\\soulmods_x64.dll",
            "C:\\Program Files (x86)\\Steam\\tier0_s64.dll",
        ] {
            assert_eq!(kind(path), Some("known_overlay"), "{path}");
        }
        assert_eq!(kind("C:\\Stuff\\mpoav.dll"), Some("unknown"));
        assert_eq!(kind("C:\\Stuff\\version.dll"), Some("unknown"));
    }

    #[test]
    fn spots_mod_loaders_in_the_game_folder() {
        let seed = Path::new("D:\\Seeds\\HFaM_1");
        let kind = |path: &str| classify_module(path, &dirs(), seed, &BTreeSet::new());
        assert_eq!(kind("C:\\Windows\\System32\\version.dll"), None);
        assert_eq!(
            kind("C:\\Games\\ELDEN RING\\Game\\dinput8.dll"),
            Some("unknown")
        );
        assert_eq!(kind("C:\\Games\\ELDEN RING\\Game\\bink2w64.dll"), None);
    }

    #[test]
    fn leaves_the_user_name_out_of_folders() {
        assert_eq!(
            shareable_folder("C:\\Users\\Ann\\AppData\\Local\\Tool\\x.dll"),
            "C:\\Users\\...\\AppData\\Local\\Tool"
        );
        assert_eq!(shareable_folder("D:\\Tools\\x.dll"), "D:\\Tools");
    }

    #[test]
    fn spots_related_programs() {
        assert!(is_cheat_program("cheatengine-x86_64-SSE4-AVX2.exe"));
        assert!(is_cheat_program("ELDEN RING v1.16 Plus 30 Trainer.exe"));
        assert!(!is_cheat_program("LiveSplit.exe"));
        assert!(is_cheat_program("jdsd_er_practice_tool.exe"));
        assert!(is_cheat_program("Elden Ring Debug Tool.exe"));
        assert!(is_cheat_program("TarnishedTool.exe"));
        assert!(is_cheat_program("my_ertool_v2.exe"));
        assert!(is_cheat_program("Cheat Engine.exe"));
        assert!(!is_cheat_program("eldenring.exe"));
        assert!(!is_cheat_program("Discord.exe"));
        assert!(mentions_elden_ring("Elden Ring Debug Tool"));
        assert!(mentions_elden_ring("save - eldenring_save_editor"));
        assert!(!mentions_elden_ring("eldentrans - Visual Studio Code"));
    }

    #[test]
    fn compares_the_package_folder() {
        let root = std::env::temp_dir().join(format!("hfam_integrity_test_{}", std::process::id()));
        let package = root.join("package");
        std::fs::create_dir_all(package.join("map")).unwrap();
        std::fs::write(package.join("regulation.bin"), b"original").unwrap();
        std::fs::write(package.join("map").join("M10.msb"), b"map").unwrap();
        std::fs::write(package.join("added.txt"), b"new").unwrap();

        let original = sha256_file(&package.join("regulation.bin")).unwrap();
        let map_hash = sha256_file(&package.join("map").join("M10.msb")).unwrap();
        let mut expected: BTreeMap<String, String> = BTreeMap::new();
        expected.insert("regulation.bin".to_string(), original.clone());
        expected.insert("map/m10.msb".to_string(), map_hash.to_uppercase()); // case doesn't matter
        expected.insert("msg/gone.fmg".to_string(), original);

        std::fs::write(package.join("regulation.bin"), b"edited").unwrap();
        let report = check_package(&package, &expected);
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(report.status, "changed");
        assert_eq!(report.changed, ["regulation.bin"]);
        assert_eq!(report.missing, ["msg/gone.fmg"]);
        assert_eq!(report.added, ["added.txt"]);
    }

    #[test]
    fn the_mods_folder_may_be_incomplete_but_not_changed() {
        let root = std::env::temp_dir().join(format!("hfam_mods_test_{}", std::process::id()));
        let mods = root.join("mods");
        std::fs::create_dir_all(mods.join("winter")).unwrap();
        let snow = mods.join("winter").join("snow.tpf");
        std::fs::write(&snow, b"snow").unwrap();
        let hash = sha256_file(&snow).unwrap();
        let expected: BTreeMap<String, String> = [
            ("winter/snow.tpf".to_string(), hash.clone()),
            ("winter/left_out.tpf".to_string(), hash),
        ]
        .into();

        // One file left out is fine, and so is the whole folder.
        assert_eq!(check_mods(&mods, &expected).status, "ok");
        assert_eq!(check_mods(&root.join("none"), &expected).status, "ok");

        std::fs::write(&snow, b"edited").unwrap();
        std::fs::write(mods.join("winter").join("regulation.bin"), b"new").unwrap();
        let report = check_mods(&mods, &expected);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(report.status, "changed");
        assert_eq!(report.changed, ["winter/snow.tpf"]);
        assert_eq!(report.added, ["winter/regulation.bin"]);
        assert!(report.missing.is_empty());
    }

    #[test]
    fn hashes_and_paths() {
        // SHA-256 of "abc", a standard test value.
        let file = std::env::temp_dir().join(format!("hfam_sha_test_{}", std::process::id()));
        std::fs::write(&file, b"abc").unwrap();
        let hash = sha256_file(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        assert_eq!(
            hash,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(normalize_relative(".\\Map\\M10.msb"), "map/m10.msb");
    }
}
