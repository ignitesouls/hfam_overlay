use crate::debug_log;
use serde::Deserialize;
use std::collections::HashMap;
use std::{fs, path::Path};

use std::sync::{Arc, RwLock};

#[derive(Default)]
pub struct AppState {
    pub key_item_quantity: u32,
    pub event_flags: HashMap<i32, bool>,
    pub goal_complete: bool,
    pub initialized: bool,
    pub death_count: u32,
    pub great_runes: i32,
    pub player_check_count: u32,
    pub team_unique_check_count: u32,
    pub player_shard_count: u32,
    pub team_unique_shard_count: u32,
    pub player_great_rune_count: u32,
    pub team_unique_great_rune_count: u32,
    pub required_unique_shards: Option<u32>,
    pub shard_requirement_met: bool,
    pub required_unique_great_runes: Option<u32>,
    pub great_rune_requirement_met: bool,
    pub victory_flag_reached: bool,
    pub finish_requirements_met: bool,
    pub player_finish_igt_ms: Option<u64>,
    pub teammate_current_igt_ms: Option<u64>,
    pub teammate_finish_igt_ms: Option<u64>,
    pub team_finished: bool,
    pub combined_finish_igt_ms: Option<u64>,
    pub combined_current_igt_ms: Option<u64>,
    pub combined_check_count: Option<u32>,
    pub combined_death_count: Option<u32>,
    /// Your teammate's done checks and shard checks, from the website's last
    /// reply. Empty when offline, on a solo run, or before they've started.
    /// The checks menu's Summary colours checks by who did them.
    pub teammate_check_flags: Vec<i32>,
    pub teammate_shard_flags: Vec<i32>,
    /// The medal you earned on this seed, from the website (medal.rs), and when
    /// it arrived. No time if you had already finished when the game started,
    /// so the big one only shows right after a finish.
    pub medal: Option<crate::overlay::medal::EarnedMedal>,
    pub medal_earned_at: Option<std::time::Instant>,
    /// True on a solo practice run (the website says so): the HUD's team card says SOLO.
    pub solo_run: bool,
    pub total_check_count: u32,
    pub pending_event_flags: Vec<PendingEventFlag>,
    pub applied_event_delivery_ids: Vec<String>,
    pub pending_death_links: Vec<PendingDeathLink>,
    pub applied_death_link_delivery_ids: Vec<String>,
    /// The map block the player is in (see er/location.rs). None while loading.
    pub current_block_id: Option<i32>,
    /// The boss fight in progress, if any (see er/location.rs).
    pub boss_fight: Option<crate::er::location::BossFight>,
    /// Whether the last upload to the website worked. None = not tried yet
    /// (or no competition file). The HUD warns when this is Some(false).
    pub site_connected: Option<bool>,
    /// Whether you have O Mother, for the checks summary. None = the overlay
    /// can't tell (no `[summary]` O Mother setting, or not loaded yet).
    pub o_mother_owned: Option<bool>,
    /// This seed's shard checks: from seed_data.bin if the seed has one
    /// (overlay/seed_file.rs), otherwise read from its regulation
    /// (overlay/seed_items.rs). None until known, or if neither worked.
    pub shard_checks: Option<Vec<i32>>,
    /// True when `shard_checks` and `o_mother_check` came from seed_data.bin:
    /// they're exact, so the regulation reading doesn't replace them.
    pub shard_checks_from_file: bool,
    /// True while the overlay's own speed key is on (ui.rs). The anticheat
    /// (integrity.rs) only reports a changed game speed when this is off.
    pub overlay_speed_on: bool,
    /// Anticheat findings (integrity.rs), sent to the website by
    /// competition.rs whenever `integrity_revision` changes. Never shown.
    pub integrity: crate::overlay::integrity::IntegrityReport,
    pub integrity_revision: u64,
    /// The check that gives O Mother in this seed, if the regulation says.
    pub o_mother_check: Option<i32>,
    /// Checks where the found-list (overlay/found.rs) credited a shard: sent
    /// to the website instead of `shard_checks` if the regulation couldn't be read.
    pub found_shard_checks: Vec<i32>,
    /// The Torrent icon's event flag (`[torrent] flag`). None while loading,
    /// or when `[torrent] show_when` isn't "flag".
    pub torrent_flag_on: Option<bool>,
    /// The last quit-out penalty: when it was added, and how much (ms).
    /// The HUD shows it for a few seconds.
    pub last_quit_out_penalty: Option<(std::time::Instant, u32)>,
    /// The characters that belong to this seed (overlay/run_character.rs).
    /// Loaded in ui.rs; the game monitor takes it when it starts.
    pub run_characters: Option<crate::overlay::run_character::RunCharacters>,
    /// The website said the loaded character isn't from this run (HUD: WRONG CHARACTER).
    pub wrong_character: bool,
    /// The website recognised a character we didn't know: the name we sent,
    /// and the name it knows it by.
    pub accepted_character: Option<(String, Option<String>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingEventFlag {
    pub delivery_id: String,
    pub event_flag: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingDeathLink {
    pub delivery_id: String,
}

pub type SharedState = Arc<RwLock<AppState>>;

pub fn create_state() -> SharedState {
    Arc::new(RwLock::new(AppState::default()))
}

#[derive(Debug, Deserialize, Clone)]
pub struct BossEntry {
    pub boss: String,
    pub place: String,
    pub flag_id: i32,
    #[serde(default)]
    pub remembrance: Option<i32>,
    /// The item lot a boss check awards (ItemLotParam), used to read what the
    /// check gives from the seed's regulation (er/regulation.rs). Item pickups
    /// leave it out: their lot is found by the check's flag.
    #[serde(default)]
    pub item_lot_id: Option<i32>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct RegionData {
    pub region_name: String,
    #[serde(default)]
    pub regions: Vec<i32>,
    #[serde(default)]
    pub bosses: Vec<BossEntry>,
}

pub type BossRegions = Vec<RegionData>;

/// Loads the localized boss data JSON file according to `language` in config.
///
/// Search order:
/// 1️⃣ `data/<language>/bosses.json`
/// 2️⃣ `data/engus/bosses.json`
/// 3️⃣ `data/bosses.json`
pub fn load_localized_boss_data(
    config_dir: &Path,
    language: &str,
    data_file: &str,
) -> Option<BossRegions> {
    // normalize language (trim + lowercase for directory consistency)
    let lang_norm = language.trim();
    let lang_norm = if lang_norm.is_empty() {
        "engus"
    } else {
        lang_norm
    };

    // construct candidate search order
    let candidates = [
        config_dir.join(format!("data/{}/{}", lang_norm, data_file)),
        config_dir.join(format!("data/engus/{}", data_file)),
        config_dir.join(format!("data/{}", data_file)),
    ];

    for path in candidates {
        if !path.exists() {
            debug_log!(
                "[hfam_overlay] ⚠ Boss data not found at '{}'",
                path.display()
            );
            continue;
        }

        match fs::read_to_string(&path) {
            Ok(contents) => match serde_json::from_str::<BossRegions>(&contents) {
                Ok(data) => {
                    debug_log!(
                        "[hfam_overlay] ✅ Loaded boss data from '{}'",
                        path.display()
                    );
                    return Some(data);
                }
                Err(e) => {
                    debug_log!(
                        "[hfam_overlay] ❌ Failed to parse JSON '{}': {:?}",
                        path.display(),
                        e
                    );
                }
            },
            Err(e) => {
                debug_log!(
                    "[hfam_overlay] ❌ Could not read '{}': {:?}",
                    path.display(),
                    e
                );
            }
        }
    }

    debug_log!("[hfam_overlay] ❌ No valid boss data file found");
    None
}