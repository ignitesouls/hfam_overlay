//! The game's speed multiplier (1.0 = normal), in CSFlipper (the game's frame
//! timing object). The same value EldenRingTool's game speed buttons change.

use eldenring::cs::CSFlipper;
use fromsoftware_shared::FromStatic;

/// The current game speed, or None if the game isn't ready yet.
pub fn try_get_game_speed() -> Option<f32> {
    unsafe { CSFlipper::instance() }
        .ok()
        .map(|flipper| flipper.game_speed)
}

/// Sets the game speed. Returns false if the game isn't ready yet.
pub fn try_set_game_speed(speed: f32) -> bool {
    match unsafe { CSFlipper::instance_mut() } {
        Ok(flipper) => {
            flipper.game_speed = speed;
            true
        }
        Err(_) => false,
    }
}