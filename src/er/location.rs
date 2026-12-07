//! Where the player is, and which boss they're fighting.
//!
//! The game splits the world into map "blocks", named like `m21_01_00_00`
//! (area 21, block 01, region 00, index 00). The Torrent icon uses the block,
//! or the boss fight in progress, to know when the seed has enabled Torrent.

use eldenring::cs::{GameDataMan, WorldChrMan};
use fromsoftware_shared::FromStatic;

/// A boss fight in progress, identified the two ways Smithbox shows a boss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BossFight {
    /// The boss's entity ID in its map. Randomizers keep it, so it identifies
    /// the arena no matter which boss was placed there.
    pub entity_id: u32,
    /// The NpcParam ID of the boss actually being fought (changes when
    /// enemies are randomized).
    pub npc_param_id: u32,
}

/// The boss fight in progress (the game is showing a boss health bar), if any.
#[inline(always)]
pub fn try_get_boss_fight() -> Option<BossFight> {
    let manager = unsafe { GameDataMan::instance().ok()? };
    manager.boss_fight_active.then_some(BossFight {
        entity_id: manager.boss_health_bar_entity_id,
        npc_param_id: manager.boss_health_bar_npc_param_id,
    })
}

/// The map block the player is in, as the game stores it (see
/// [`map_name`] for the readable form). `None` on menus and loading screens.
#[inline(always)]
pub fn try_get_current_block_id() -> Option<i32> {
    let Ok(world_chr_man) = (unsafe { WorldChrMan::instance() }) else {
        return None;
    };
    let Some(player_ptr) = &world_chr_man.main_player else {
        return None;
    };
    let player = player_ptr.as_ref();
    let block_id = i32::from(player.current_block_id);
    // -1 means "not in any map" (for example while loading).
    (block_id != -1).then_some(block_id)
}

/// The four parts of a block ID: [area, block, region, index].
pub fn block_parts(block_id: i32) -> [u8; 4] {
    let id = block_id as u32;
    [
        (id >> 24) as u8,
        (id >> 16) as u8,
        (id >> 8) as u8,
        id as u8,
    ]
}

/// The readable map name, e.g. `m21_01_00_00`.
pub fn map_name(block_id: i32) -> String {
    let [area, block, region, index] = block_parts(block_id);
    format!("m{area:02}_{block:02}_{region:02}_{index:02}")
}

#[cfg(test)]
mod tests {
    use super::{block_parts, map_name};

    #[test]
    fn splits_and_names_block_ids() {
        // m61_44_45_00 = area 61, block 44, region 45, index 0
        let id = (61 << 24) | (44 << 16) | (45 << 8);
        assert_eq!(block_parts(id), [61, 44, 45, 0]);
        assert_eq!(map_name(id), "m61_44_45_00");
        assert_eq!(map_name(10 << 24), "m10_00_00_00");
    }
}
