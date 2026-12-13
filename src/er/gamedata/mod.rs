use eldenring::cs::GameDataMan;
use fromsoftware_shared::FromStatic;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameDataSnapshot {
    pub death_count: u32,
    pub play_time_ms: u32,
}

pub fn read_game_data() -> Option<GameDataSnapshot> {
    let manager = unsafe { GameDataMan::instance().ok()? };
    Some(GameDataSnapshot {
        death_count: manager.death_count,
        play_time_ms: manager.play_time,
    })
}

/// Adds `ms` to the in-game time (the quit-out penalty). The game keeps
/// counting from the new value and saves it like normal time. Returns the new
/// time, or None if no save is loaded.
pub fn add_to_igt(ms: u32) -> Option<u32> {
    let manager = unsafe { GameDataMan::instance_mut().ok()? };
    manager.play_time = manager.play_time.saturating_add(ms);
    Some(manager.play_time)
}