//! Turns the game's "press OK" pop-up messages into blinking messages.
//!
//! Some story messages stop the game until they're confirmed, like Shadow of
//! the Erdtree's "Somewhere, a great rune has broken…" near Shadow Keep. In a
//! race that costs time, so this turns them into blinking messages: the same
//! text, shown at the top of the screen, fading away by itself.
//!
//! How it works
//! ------------
//! The game's event scripts (EMEVD files, one per map plus `common`) show
//! those pop-ups with instruction 2007[01] "Display Generic Dialog", and
//! blinking messages with 2007[04] "Display Blinking Message". Both start with
//! the message's text ID, so changing an instruction's number from 1 to 4
//! turns one into the other.
//!
//! The game keeps each loaded event script in memory. A background thread
//! looks for them (they start with the bytes `EVD\0`), checks each really is
//! an event script, and changes every one-button (or no-button) Generic
//! Dialog into a Blinking Message. Two-button dialogs (yes/no questions) are
//! left alone: the script needs the answer.
//!
//! It searches after each loading screen, when you move to another map area,
//! and once a minute, because the game loads a map's script when you get near.
//! Turn it off with `[messages] popups_to_blinking=false` in overlay_config.toml.
//!
//! Event script layout (Elden Ring, 64-bit, little-endian; see SoulsFormats'
//! EMEVD.cs and DarkScript3's er-common.emedf.json):
//!   0x00  "EVD\0"            0x04  0 (little-endian)   0x05  0xFF (64-bit)
//!   0x08  version 0xCC/0xCD  0x0C  file size
//!   0x20  instruction count  0x28  where the instructions start
//!   0x70  arguments size     0x78  where the arguments start
//! Each instruction is 0x20 bytes: bank (i32), number (i32), arguments size
//! (u64), arguments position (u64, from the start of the arguments).
//! Display Generic Dialog's arguments: message ID (i32), dialog type (i16),
//! number of buttons (i16: 1 = one, 2 = two, 6 = none), entity, distance.

use std::{
    collections::HashSet,
    ffi::c_void,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use windows_sys::Win32::System::{
    Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory},
    Memory::{
        MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY,
        PAGE_READWRITE, VirtualQuery,
    },
    Threading::GetCurrentProcess,
};

use crate::er::location::try_get_current_block_id;
use crate::overlay::config::SharedConfig;

/// "EVD\0" read as a little-endian u32.
const MAGIC: u32 = u32::from_le_bytes(*b"EVD\0");
const HEADER_SIZE: usize = 0x90;
const INSTRUCTION_SIZE: usize = 0x20;
/// Event scripts are well under this; anything bigger isn't one.
const MAX_FILE_SIZE: usize = 64 * 1024 * 1024;

const BANK_MESSAGES: i32 = 2007;
const DISPLAY_GENERIC_DIALOG: i32 = 1;
const DISPLAY_BLINKING_MESSAGE: i32 = 4;
/// Number-of-buttons values that only need confirming: one button, no buttons.
const CONFIRM_ONLY: [i16; 2] = [1, 6];

/// One pop-up instruction that can become a blinking message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupInstruction {
    /// Where its instruction number is, counted from the start of the file.
    pub number_offset: usize,
    /// The text it shows (an ID in the game's event text).
    pub message_id: i32,
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}
fn read_i32(bytes: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}
fn read_i16(bytes: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}
fn read_u64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// The size an event script says it is, from its first 16 bytes, or None if
/// these bytes don't start an Elden Ring event script.
pub fn script_size(header: &[u8]) -> Option<usize> {
    if read_u32(header, 0)? != MAGIC || *header.get(4)? != 0 || *header.get(5)? != 0xFF {
        return None;
    }
    if !matches!(read_u32(header, 8)?, 0xCC | 0xCD) {
        return None;
    }
    let size = read_u32(header, 0x0C)? as usize;
    (HEADER_SIZE..=MAX_FILE_SIZE).contains(&size).then_some(size)
}

/// The pop-ups in one event script that only need confirming.
///
/// `file` is the whole script; `base` is its address in memory. The game may
/// have turned the positions in it into addresses when it loaded the file,
/// so both forms are understood. Returns None if it isn't a valid script.
pub fn confirm_only_popups(file: &[u8], base: usize) -> Option<Vec<PopupInstruction>> {
    let size = script_size(file)?;
    if file.len() < size {
        return None;
    }
    let len = size as u64;
    // A position in the file, whether stored as an offset or as an address.
    let resolve = |value: u64| -> Option<usize> {
        if value < len {
            Some(value as usize)
        } else {
            let start = base as u64;
            (value >= start && value < start + len).then(|| (value - start) as usize)
        }
    };

    let count = read_u64(file, 0x20)? as usize;
    let instructions = resolve(read_u64(file, 0x28)?)?;
    let args_size = read_u64(file, 0x70)? as usize;
    let args_start = resolve(read_u64(file, 0x78)?)?;
    if count > size / INSTRUCTION_SIZE
        || instructions + count * INSTRUCTION_SIZE > size
        || args_start + args_size > size
    {
        return None;
    }

    let mut found = Vec::new();
    for index in 0..count {
        let at = instructions + index * INSTRUCTION_SIZE;
        if read_i32(file, at)? != BANK_MESSAGES || read_i32(file, at + 4)? != DISPLAY_GENERIC_DIALOG {
            continue;
        }
        let arg_bytes = read_u64(file, at + 8)? as usize;
        if arg_bytes < 8 {
            continue;
        }
        // Argument positions count from the start of the arguments section
        // (or are addresses, once loaded).
        let raw = read_u64(file, at + 0x10)?;
        let args = if raw < args_size as u64 {
            args_start + raw as usize
        } else {
            match resolve(raw) {
                Some(position) => position,
                None => continue,
            }
        };
        if args + 8 > size {
            continue;
        }
        let buttons = read_i16(file, args + 6)?;
        if CONFIRM_ONLY.contains(&buttons) {
            found.push(PopupInstruction {
                number_offset: at + 4,
                message_id: read_i32(file, args)?,
            });
        }
    }
    Some(found)
}

// ---------- Searching the game's memory ----------

/// Copies bytes out of our own process. Returns false if they can't be read
/// (for example, the game freed them a moment ago), instead of crashing.
fn read_memory(address: usize, buffer: &mut [u8]) -> bool {
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const c_void,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &mut read,
        )
    };
    ok != 0 && read == buffer.len()
}

fn write_i32(address: usize, value: i32) -> bool {
    let bytes = value.to_le_bytes();
    let mut written = 0usize;
    let ok = unsafe {
        WriteProcessMemory(
            GetCurrentProcess(),
            address as *const c_void,
            bytes.as_ptr().cast(),
            bytes.len(),
            &mut written,
        )
    };
    ok != 0 && written == bytes.len()
}

/// The game's own readable data (heap memory), as (start, size) ranges.
fn readable_regions() -> Vec<(usize, usize)> {
    let mut regions = Vec::new();
    let mut address = 0usize;
    loop {
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let got = unsafe {
            VirtualQuery(
                address as *const c_void,
                &mut info,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if got == 0 {
            break;
        }
        let start = info.BaseAddress as usize;
        let size = info.RegionSize;
        let protect = info.Protect;
        let readable = protect & (PAGE_READWRITE | PAGE_READONLY) != 0
            && protect & (PAGE_GUARD | PAGE_NOACCESS) == 0;
        if info.State == MEM_COMMIT && info.Type == MEM_PRIVATE && readable {
            regions.push((start, size));
        }
        match start.checked_add(size) {
            Some(next) if next > address => address = next,
            _ => break,
        }
    }
    regions
}

/// Overwrites a buffer with zeros in a way the compiler can't skip. Our own
/// copies of scripts are wiped after use, so a later search never finds a
/// stale copy in memory we've freed (and never writes into it).
fn wipe(buffer: &mut [u8]) {
    for byte in buffer.iter_mut() {
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
}

/// What one search found and changed.
#[derive(Debug, Default)]
pub struct ScanReport {
    pub scripts: usize,
    /// Message IDs of the pop-ups changed this time.
    pub converted: Vec<i32>,
}

/// Searches memory for event scripts and changes their confirm-only pop-ups.
/// The game's memory blocks start on 8-byte boundaries, so only those
/// positions are checked (8 times faster than every byte).
pub fn scan_and_convert() -> ScanReport {
    const CHUNK: usize = 4 * 1024 * 1024;
    let mut report = ScanReport::default();
    let mut chunk = vec![0u8; CHUNK];
    // Our own buffer is in the memory being searched: skip it.
    let own = chunk.as_ptr() as usize..chunk.as_ptr() as usize + CHUNK;
    let mut seen = HashSet::new();

    for (start, size) in readable_regions() {
        let mut offset = 0;
        while offset < size {
            let length = CHUNK.min(size - offset);
            let address = start + offset;
            offset += length;
            // Skip the part of memory holding our own buffer (copying it onto
            // itself would be pointless; the game's scripts live elsewhere).
            let overlaps_own = address < own.end && own.start < address + length;
            if overlaps_own || !read_memory(address, &mut chunk[..length]) {
                continue;
            }
            for position in (0..length.saturating_sub(3)).step_by(8) {
                if read_u32(&chunk, position) != Some(MAGIC) {
                    continue;
                }
                let base = address + position;
                if seen.insert(base) {
                    convert_script(base, &mut report);
                }
            }
        }
    }
    wipe(&mut chunk);
    report
}

/// Checks the script at `base` and changes its confirm-only pop-ups.
fn convert_script(base: usize, report: &mut ScanReport) {
    // Read the header first (it may run past the chunk), then the whole script.
    let mut header = [0u8; 16];
    let size = if read_memory(base, &mut header) { script_size(&header) } else { None };
    wipe(&mut header);
    let Some(size) = size else {
        return;
    };
    let mut file = vec![0u8; size];
    let popups = if read_memory(base, &mut file) { confirm_only_popups(&file, base) } else { None };
    if let Some(popups) = popups {
        report.scripts += 1;
        for popup in popups {
            // Change it only if it's still a Generic Dialog right now.
            let address = base + popup.number_offset;
            let mut current = [0u8; 4];
            if read_memory(address, &mut current)
                && i32::from_le_bytes(current) == DISPLAY_GENERIC_DIALOG
                && write_i32(address, DISPLAY_BLINKING_MESSAGE)
            {
                report.converted.push(popup.message_id);
            }
        }
    }
    wipe(&mut file);
}

/// Is the feature on? (`[messages] popups_to_blinking`, on unless turned off.)
fn enabled(config: &SharedConfig) -> bool {
    config
        .read()
        .ok()
        .and_then(|snapshot| snapshot.config.clone())
        .is_none_or(|config| config.messages.popups_to_blinking)
}

/// Starts the background search. It stops when `stop` is set.
pub fn start_popup_converter(stop: Arc<AtomicBool>, config: SharedConfig) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        // After a loading screen or a new map area, wait this long (the game
        // loads the area's scripts), then search.
        const SETTLE: Duration = Duration::from_secs(2);
        // Search again at least this often while playing.
        const EVERY: Duration = Duration::from_secs(60);
        // But never more often than this (moving across the open world changes area often).
        const MIN_GAP: Duration = Duration::from_secs(15);

        let mut last_block: Option<i32> = None;
        let mut last_scan: Option<Instant> = None;
        let mut scan_at: Option<Instant> = None;

        while !stop.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(500));
            let now = Instant::now();
            let block = try_get_current_block_id();
            if block.is_none() {
                // Loading screen or menu: search once the game is back.
                last_block = None;
                continue;
            }
            if block != last_block {
                // Just loaded in, or walked into another map area.
                scan_at.get_or_insert(now + SETTLE);
                last_block = block;
            }
            if last_scan.is_none_or(|at| now.duration_since(at) >= EVERY) {
                scan_at.get_or_insert(now);
            }
            let due = scan_at.is_some_and(|at| now >= at)
                && last_scan.is_none_or(|at| now.duration_since(at) >= MIN_GAP);
            if !due || !enabled(&config) {
                continue;
            }
            scan_at = None;
            last_scan = Some(now);

            let started = Instant::now();
            let report = scan_and_convert();
            // Shown in the overlay console ([common] console=true).
            if report.converted.is_empty() {
                crate::debug_log!(
                    "[hfam_overlay] Pop-up messages: {} event scripts checked, nothing to change ({} ms).",
                    report.scripts,
                    started.elapsed().as_millis()
                );
            } else {
                crate::debug_log!(
                    "[hfam_overlay] Pop-up messages: turned {} into blinking messages (text IDs {:?}) in {} event scripts ({} ms).",
                    report.converted.len(),
                    report.converted,
                    report.scripts,
                    started.elapsed().as_millis()
                );
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a small event script with these (bank, number, buttons) instructions.
    fn script(instructions: &[(i32, i32, i16)]) -> Vec<u8> {
        let instructions_at = HEADER_SIZE;
        let args_at = instructions_at + instructions.len() * INSTRUCTION_SIZE;
        let size = args_at + instructions.len() * 16;
        let mut file = vec![0u8; size];
        file[0..4].copy_from_slice(b"EVD\0");
        file[4] = 0;
        file[5] = 0xFF;
        file[6] = 1;
        file[7] = 0xFF;
        file[8..12].copy_from_slice(&0xCDu32.to_le_bytes());
        file[0x0C..0x10].copy_from_slice(&(size as u32).to_le_bytes());
        file[0x20..0x28].copy_from_slice(&(instructions.len() as u64).to_le_bytes());
        file[0x28..0x30].copy_from_slice(&(instructions_at as u64).to_le_bytes());
        file[0x70..0x78].copy_from_slice(&((instructions.len() * 16) as u64).to_le_bytes());
        file[0x78..0x80].copy_from_slice(&(args_at as u64).to_le_bytes());
        for (index, &(bank, number, buttons)) in instructions.iter().enumerate() {
            let at = instructions_at + index * INSTRUCTION_SIZE;
            file[at..at + 4].copy_from_slice(&bank.to_le_bytes());
            file[at + 4..at + 8].copy_from_slice(&number.to_le_bytes());
            file[at + 8..at + 16].copy_from_slice(&16u64.to_le_bytes());
            file[at + 16..at + 24].copy_from_slice(&((index * 16) as u64).to_le_bytes());
            let args = args_at + index * 16;
            file[args..args + 4].copy_from_slice(&(20_000 + index as i32).to_le_bytes());
            file[args + 6..args + 8].copy_from_slice(&buttons.to_le_bytes());
        }
        file
    }

    #[test]
    fn finds_confirm_only_popups() {
        let file = script(&[(2007, 1, 1), (2007, 1, 2), (2003, 1, 1), (2007, 4, 0), (2007, 1, 6)]);
        let found = confirm_only_popups(&file, 0x1000_0000).expect("valid script");
        assert_eq!(
            found.iter().map(|p| p.message_id).collect::<Vec<_>>(),
            vec![20_000, 20_004]
        );
        // The number to change is the second field of the instruction.
        assert_eq!(found[0].number_offset, HEADER_SIZE + 4);
        assert_eq!(read_i32(&file, found[0].number_offset), Some(1));
    }

    #[test]
    fn understands_positions_turned_into_addresses() {
        let base = 0x7ff6_0000_0000usize;
        let mut file = script(&[(2007, 1, 1)]);
        let instructions_at = read_u64(&file, 0x28).unwrap() as usize;
        let args_at = read_u64(&file, 0x78).unwrap() as usize;
        file[0x28..0x30].copy_from_slice(&((base + instructions_at) as u64).to_le_bytes());
        file[0x78..0x80].copy_from_slice(&((base + args_at) as u64).to_le_bytes());
        let at = instructions_at + 16;
        file[at..at + 8].copy_from_slice(&((base + args_at) as u64).to_le_bytes());
        let found = confirm_only_popups(&file, base).expect("valid script");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].message_id, 20_000);
    }

    #[test]
    fn rejects_things_that_are_not_scripts() {
        assert_eq!(script_size(b"EVD\0\x01\xFF\x01\xFF\xCD\0\0\0\0\x10\0\0"), None); // big-endian
        assert_eq!(script_size(b"EVD\0\0\0\x01\xFF\xCD\0\0\0\0\x10\0\0"), None); // 32-bit
        assert_eq!(script_size(b"EVD\0\0\xFF\x01\xFF\x99\0\0\0\0\x10\0\0"), None); // unknown version
        let mut file = script(&[(2007, 1, 1)]);
        file[0x20..0x28].copy_from_slice(&1_000_000u64.to_le_bytes()); // impossible count
        assert_eq!(confirm_only_popups(&file, 0), None);
        let short = script(&[(2007, 1, 1)]);
        assert_eq!(confirm_only_popups(&short[..HEADER_SIZE], 0), None);
    }
}