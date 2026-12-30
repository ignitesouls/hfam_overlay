use std::{
    fs,
    path::Path,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use crossbeam::channel::{Receiver, Sender, bounded};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

use crate::{
    debug_log,
    overlay::{
        data::SharedState,
        game_monitor::MonitorObservation,
        integrity::IntegrityReport,
        medal::{EarnedMedal, Medal},
    },
};

// Generous: the website's first answer can take several seconds while it wakes up.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const ERROR_LOG_INTERVAL: Duration = Duration::from_secs(30);
/// How long to wait before retrying when the website refuses the overlay file
/// itself (e.g. an old copy after the seed was downloaded again). Retrying
/// fast won't help, but the player may fix it, so it keeps trying slowly.
const REFUSED_RETRY_DELAY: Duration = Duration::from_secs(60);

/// The full competition settings once the website has sent the seed's
/// manifest (win flag, shard rules...). None until then. Shared with the game
/// monitor, which starts sending progress as soon as it turns Some.
pub type SharedCompetition = Arc<RwLock<Option<CompetitionSettings>>>;

/// How long to wait before connection attempt number `attempt` + 1:
/// 2 s, 5 s, 10 s, 20 s, then every 30 s.
pub fn retry_delay(attempt: u32) -> Duration {
    Duration::from_secs(match attempt {
        0 | 1 => 2,
        2 => 5,
        3 => 10,
        4 => 20,
        _ => 30,
    })
}
const TELEMETRY_QUEUE_CAPACITY: usize = 8;
const DEFAULT_DEATH_LINK_REBOUND_SECONDS: u64 = 30;

fn default_seed_name() -> String {
    "HFaM Seed".to_string()
}

fn default_death_link_rebound_seconds() -> u64 {
    DEFAULT_DEATH_LINK_REBOUND_SECONDS
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CollectibleDisplayMode {
    #[default]
    Shards,
    GreatRunes,
    Both,
}

impl CollectibleDisplayMode {
    pub fn shows_shards(self) -> bool {
        matches!(self, Self::Shards | Self::Both)
    }

    pub fn shows_great_runes(self) -> bool {
        matches!(self, Self::GreatRunes | Self::Both)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct EventFlagMirror {
    pub source_event_flag: i32,
    pub target_event_flag: i32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CompetitionSettings {
    #[serde(default = "default_seed_name")]
    pub seed_name: String,
    pub api_url: String,
    pub assignment_id: String,
    pub assignment_token: String,
    pub seed_id: String,
    #[serde(default)]
    pub win_condition_flag: i32,
    #[serde(default)]
    pub shard_event_flags: Vec<i32>,
    #[serde(default)]
    pub great_rune_event_flags: Vec<i32>,
    #[serde(default)]
    pub event_flag_mirrors: Vec<EventFlagMirror>,
    #[serde(default)]
    pub required_unique_shards: Option<u32>,
    #[serde(default)]
    pub required_unique_great_runes: Option<u32>,
    #[serde(default)]
    pub collectible_display_mode: CollectibleDisplayMode,
    #[serde(default)]
    pub death_link_enabled: bool,
    #[serde(default = "default_death_link_rebound_seconds")]
    pub death_link_rebound_seconds: u64,
    /// A practice seed (the 2x speed key works). Only the website can say so:
    /// "skip" means it's never read from the player's file.
    #[serde(skip)]
    pub is_practice: bool,
    /// What the player chose on the website's Settings page. Same rule: only
    /// the website can set these.
    #[serde(skip)]
    pub player: PlayerSettings,
}

/// The overlay part of the website's Settings page.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct PlayerSettings {
    pub show_fps: bool,
    /// "en" or "fr".
    pub language: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CompetitionFile {
    competition: CompetitionSettings,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ManifestRequest<'a> {
    version: u8,
    action: &'static str,
    assignment_id: &'a str,
    seed_id: &'a str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestResponse {
    version: u8,
    seed_id: String,
    /// "practice", "official" or "playoff" (older websites don't send it).
    #[serde(default)]
    race_kind: Option<String>,
    win_condition_flag: i32,
    required_unique_shards: Option<u32>,
    #[serde(default)]
    required_unique_great_runes: Option<u32>,
    #[serde(default)]
    collectible_display_mode: CollectibleDisplayMode,
    shard_flags: Vec<ManifestShard>,
    #[serde(default)]
    great_rune_flags: Vec<ManifestShard>,
    #[serde(default)]
    event_flag_mirrors: Vec<ManifestEventFlagMirror>,
    #[serde(default)]
    death_link_enabled: bool,
    #[serde(default = "default_death_link_rebound_seconds")]
    death_link_rebound_seconds: u64,
    /// Added 30 Dec 2026.
    #[serde(default)]
    player_settings: Option<PlayerSettings>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestEventFlagMirror {
    source_event_flag: i32,
    target_event_flag: i32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestShard {
    event_flag: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotRequest<'a> {
    version: u8,
    action: &'static str,
    assignment_id: &'a str,
    seed_id: &'a str,
    /// Which character is loaded, and whether it started on this seed
    /// (overlay/run_character.rs).
    character_key: &'a str,
    character_started_here: bool,
    active_event_flags: &'a [i32],
    active_check_flags: &'a [i32],
    active_mirror_flags: &'a [i32],
    current_igt_ms: u32,
    death_count: u32,
    check_count: u32,
    shard_count: u32,
    /// The seed's shard checks, read from its regulation, plus the checks the
    /// found-list credited. The website counts team shards from these when
    /// the seed has no shard flags typed in.
    shard_check_flags: &'a [i32],
    applied_event_delivery_ids: &'a [String],
    applied_death_link_delivery_ids: &'a [String],
    /// Anticheat findings (integrity.rs), only when something new was found
    /// since the last upload the website accepted. Organizers only.
    #[serde(skip_serializing_if = "Option::is_none")]
    integrity: Option<&'a IntegrityReport>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotResponse {
    player_check_count: u32,
    team_unique_check_count: u32,
    player_shard_count: u32,
    team_unique_shard_count: u32,
    #[serde(default)]
    player_great_rune_count: u32,
    #[serde(default)]
    team_unique_great_rune_count: u32,
    required_unique_shards: Option<u32>,
    shard_requirement_met: bool,
    #[serde(default)]
    required_unique_great_runes: Option<u32>,
    #[serde(default = "default_true")]
    great_rune_requirement_met: bool,
    victory_flag_reached: bool,
    finish_requirements_met: bool,
    player_finish_igt_ms: Option<u64>,
    teammate_current_igt_ms: Option<u64>,
    teammate_finish_igt_ms: Option<u64>,
    team_finished: bool,
    combined_finish_igt_ms: Option<u64>,
    combined_current_igt_ms: Option<u64>,
    combined_check_count: Option<u32>,
    combined_death_count: Option<u32>,
    /// The name the website knows this character by.
    #[serde(default)]
    character_key: Option<String>,
    /// Added Dec 2026 (older websites don't send them, hence the defaults).
    #[serde(default)]
    teammate_check_flags: Vec<i32>,
    #[serde(default)]
    teammate_shard_flags: Vec<i32>,
    #[serde(default)]
    solo_run: bool,
    /// Your medal, once you've finished a seed that has an author time.
    #[serde(default)]
    medal: Option<MedalReply>,
    #[serde(default)]
    event_flag_deliveries: Vec<EventFlagDelivery>,
    #[serde(default)]
    death_link_deliveries: Vec<DeathLinkDelivery>,
}

/// {"finisher": 1, "medal": "gold"}: 1 = you beat the final boss before your
/// teammate, 2 = after.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct MedalReply {
    finisher: u32,
    medal: String,
}

impl MedalReply {
    fn earned(&self) -> Option<EarnedMedal> {
        Some(EarnedMedal {
            medal: Medal::from_name(&self.medal)?,
            first_finisher: self.finisher == 1,
        })
    }
}

#[derive(Debug, Deserialize)]
struct EventFlagDelivery {
    #[serde(alias = "deliveryId")]
    delivery_id: String,
    #[serde(alias = "eventFlag")]
    event_flag: i32,
}

#[derive(Debug, Deserialize)]
struct DeathLinkDelivery {
    #[serde(alias = "deliveryId")]
    delivery_id: String,
}

pub struct CompetitionRuntime {
    settings: Option<CompetitionSettings>,
    sender: Option<Sender<MonitorObservation>>,
    receiver: Option<Receiver<MonitorObservation>>,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
    /// The full settings, once the website has answered (see SharedCompetition).
    live: SharedCompetition,
}

impl CompetitionRuntime {
    /// Reads competition_config.toml. Only the file itself is checked here (no
    /// network), so a slow or unreachable website can't stop the overlay from
    /// knowing which seed this is. Connecting happens in start(), with retries.
    /// The error is only for a missing-or-broken file, never for the network.
    pub fn load(directory: &Path) -> (Self, Option<String>) {
        let path = directory.join("competition_config.toml");
        if !path.exists() {
            return (Self::disabled(), None);
        }

        let settings = fs::read_to_string(&path)
            .map_err(|error| format!("Failed to read {}: {error}", path.display()))
            .and_then(|source| {
                toml::from_str::<CompetitionFile>(&source)
                    .map_err(|error| format!("Failed to parse {}: {error}", path.display()))
            })
            .and_then(|file| validate_settings(file.competition));

        match settings {
            Ok(settings) => {
                let (sender, receiver) = bounded(TELEMETRY_QUEUE_CAPACITY);
                (
                    Self {
                        settings: Some(settings),
                        sender: Some(sender),
                        receiver: Some(receiver),
                        stop: Arc::new(AtomicBool::new(false)),
                        worker: None,
                        live: Arc::new(RwLock::new(None)),
                    },
                    None,
                )
            }
            Err(error) => (Self::disabled(), Some(error)),
        }
    }

    fn disabled() -> Self {
        Self {
            settings: None,
            sender: None,
            receiver: None,
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
            live: Arc::new(RwLock::new(None)),
        }
    }

    /// The overlay file's settings: which seed and player this copy belongs
    /// to. Some whenever competition_config.toml is valid, even before (or
    /// without) a connection. The win flag and shard rules only arrive with
    /// the website's manifest: see live().
    pub fn settings(&self) -> Option<&CompetitionSettings> {
        self.settings.as_ref()
    }

    /// The full settings once connected; shared with the game monitor.
    pub fn live(&self) -> SharedCompetition {
        self.live.clone()
    }

    pub fn sender(&self) -> Option<Sender<MonitorObservation>> {
        self.sender.clone()
    }

    pub fn start(&mut self, state: SharedState) {
        self.stop();
        let (Some(settings), Some(receiver)) = (self.settings.clone(), self.receiver.take()) else {
            return;
        };
        self.stop.store(false, Ordering::Release);
        let stop = self.stop.clone();
        let live = self.live.clone();
        self.worker = thread::Builder::new()
            .name("hfam-telemetry".to_string())
            .spawn(move || connect_then_upload(settings, live, receiver, state, stop))
            .ok();
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for CompetitionRuntime {
    fn drop(&mut self) {
        self.stop();
    }
}

fn validate_settings(mut settings: CompetitionSettings) -> Result<CompetitionSettings, String> {
    if settings.seed_name.trim().is_empty() {
        return Err("Competition seed_name is required.".to_string());
    }
    if !(settings.api_url.starts_with("https://")
        || settings.api_url.starts_with("http://localhost"))
    {
        return Err("Competition api_url must use HTTPS (or localhost HTTP).".to_string());
    }
    if settings.assignment_id.trim().is_empty() || settings.seed_id.trim().is_empty() {
        return Err("Competition assignment_id and seed_id are required.".to_string());
    }
    if settings.assignment_token.len() != 64
        || !settings
            .assignment_token
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("Competition assignment_token must be a 64-character token.".to_string());
    }
    if settings.win_condition_flag < 0
        || settings.shard_event_flags.iter().any(|flag| *flag < 0)
        || settings.great_rune_event_flags.iter().any(|flag| *flag < 0)
        || settings
            .event_flag_mirrors
            .iter()
            .any(|mapping| mapping.source_event_flag < 0 || mapping.target_event_flag < 0)
    {
        return Err("Competition event flags must be non-negative.".to_string());
    }
    if settings.required_unique_shards == Some(0) {
        return Err("Competition required_unique_shards must be greater than zero.".to_string());
    }
    if settings.required_unique_great_runes == Some(0) {
        return Err(
            "Competition required_unique_great_runes must be greater than zero.".to_string(),
        );
    }
    if settings.death_link_rebound_seconds == 0 {
        return Err("Competition death-link settings are invalid.".to_string());
    }
    settings.shard_event_flags.sort_unstable();
    settings.shard_event_flags.dedup();
    settings.great_rune_event_flags.sort_unstable();
    settings.great_rune_event_flags.dedup();
    settings
        .event_flag_mirrors
        .sort_unstable_by_key(|mapping| mapping.source_event_flag);
    settings
        .event_flag_mirrors
        .dedup_by_key(|mapping| mapping.source_event_flag);
    if settings
        .shard_event_flags
        .contains(&settings.win_condition_flag)
        || settings
            .great_rune_event_flags
            .contains(&settings.win_condition_flag)
    {
        return Err("The win condition flag cannot also be a collectible flag.".to_string());
    }
    if settings
        .shard_event_flags
        .iter()
        .any(|flag| settings.great_rune_event_flags.contains(flag))
    {
        return Err("An event flag cannot be both a shard and a great rune.".to_string());
    }
    Ok(settings)
}

/// Why a manifest request failed. `refused` = the website answered and said
/// no (a 4xx other than "timeout"/"too many requests"), e.g. an old copy of
/// the seed after downloading it again. Anything else is worth retrying soon.
struct ManifestError {
    message: String,
    refused: bool,
}

fn fetch_manifest(
    client: &Client,
    settings: CompetitionSettings,
) -> Result<CompetitionSettings, ManifestError> {
    let request = ManifestRequest {
        version: 1,
        action: "manifest",
        assignment_id: &settings.assignment_id,
        seed_id: &settings.seed_id,
    };
    let manifest = client
        .post(&settings.api_url)
        .bearer_auth(&settings.assignment_token)
        .json(&request)
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.json::<ManifestResponse>())
        .map_err(|error| ManifestError {
            refused: error.status().is_some_and(|status| {
                status.is_client_error() && status.as_u16() != 408 && status.as_u16() != 429
            }),
            message: format!("Could not load the private seed manifest: {error}"),
        })?;

    apply_manifest(settings, manifest).map_err(|message| ManifestError {
        message,
        refused: true,
    })
}

/// Sleeps for `delay`, waking every quarter second to see if the overlay is
/// shutting down. Returns false if it is.
fn sleep_unless_stopped(delay: Duration, stop: &AtomicBool) -> bool {
    let until = Instant::now() + delay;
    while Instant::now() < until {
        if stop.load(Ordering::Acquire) {
            return false;
        }
        thread::sleep(Duration::from_millis(250));
    }
    !stop.load(Ordering::Acquire)
}

/// The telemetry thread: keeps asking the website for this seed's manifest
/// until it answers (2 s, 5 s, 10 s, 20 s, then every 30 s), then uploads
/// progress for the rest of the session. Before this, one failed first
/// request left the overlay disconnected until the game was restarted.
fn connect_then_upload(
    settings: CompetitionSettings,
    live: SharedCompetition,
    receiver: Receiver<MonitorObservation>,
    state: SharedState,
    stop: Arc<AtomicBool>,
) {
    let client = match Client::builder().timeout(REQUEST_TIMEOUT).build() {
        Ok(client) => client,
        Err(error) => {
            debug_log!("[hfam_telemetry] Could not create HTTP client: {error}");
            return;
        }
    };

    let mut attempt = 0u32;
    let mut last_error_log: Option<Instant> = None;
    let full = loop {
        if stop.load(Ordering::Acquire) {
            return;
        }
        match fetch_manifest(&client, settings.clone()) {
            Ok(full) => break full,
            Err(error) => {
                attempt += 1;
                if let Ok(mut state) = state.write() {
                    state.site_connected = Some(false); // HUD: NOT CONNECTED
                }
                if last_error_log.is_none_or(|logged_at| logged_at.elapsed() >= ERROR_LOG_INTERVAL)
                {
                    debug_log!(
                        "[hfam_telemetry] Connecting failed (try {attempt}), will retry: {}",
                        error.message
                    );
                    last_error_log = Some(Instant::now());
                }
                let delay = if error.refused {
                    REFUSED_RETRY_DELAY
                } else {
                    retry_delay(attempt)
                };
                if !sleep_unless_stopped(delay, &stop) {
                    return;
                }
            }
        }
    };

    debug_log!(
        "[hfam_telemetry] Connected: seed manifest loaded (after {} failed tries)",
        attempt
    );
    // The website answered with this player's seed, so the connection and the
    // overlay file both work: show CONNECTED now, on the title screen, rather
    // than waiting for the first progress upload (which needs a loaded save).
    if let Ok(mut state) = state.write() {
        state.site_connected = Some(true);
    }
    if let Ok(mut live) = live.write() {
        *live = Some(full.clone());
    }
    upload_loop(full, client, receiver, state, stop);
}

fn apply_manifest(
    mut settings: CompetitionSettings,
    manifest: ManifestResponse,
) -> Result<CompetitionSettings, String> {
    if manifest.version != 1 || manifest.seed_id != settings.seed_id {
        return Err(
            "The telemetry service returned a manifest for the wrong seed or version.".to_string(),
        );
    }

    settings.is_practice = manifest.race_kind.as_deref() == Some("practice");
    settings.player = manifest.player_settings.unwrap_or_default();
    settings.win_condition_flag = manifest.win_condition_flag;
    settings.required_unique_shards = manifest.required_unique_shards;
    settings.required_unique_great_runes = manifest.required_unique_great_runes;
    settings.collectible_display_mode = manifest.collectible_display_mode;
    settings.shard_event_flags = manifest
        .shard_flags
        .into_iter()
        .map(|shard| shard.event_flag)
        .collect();
    settings.great_rune_event_flags = manifest
        .great_rune_flags
        .into_iter()
        .map(|great_rune| great_rune.event_flag)
        .collect();
    settings.event_flag_mirrors = manifest
        .event_flag_mirrors
        .into_iter()
        .map(|mapping| EventFlagMirror {
            source_event_flag: mapping.source_event_flag,
            target_event_flag: mapping.target_event_flag,
        })
        .collect();
    settings.death_link_enabled = manifest.death_link_enabled;
    settings.death_link_rebound_seconds = manifest.death_link_rebound_seconds;
    validate_settings(settings)
}

fn upload_loop(
    settings: CompetitionSettings,
    client: Client,
    receiver: Receiver<MonitorObservation>,
    state: SharedState,
    stop: Arc<AtomicBool>,
) {
    let mut last_error_log: Option<Instant> = None;
    // The anticheat report revision the website has accepted (0 = none yet).
    let mut sent_integrity_revision = 0u64;
    // Whether you were still playing at some point since the game started. If
    // not, this is a finished run opened again: no big medal for that.
    let mut was_playing = false;

    while !stop.load(Ordering::Acquire) {
        let observation = match receiver.recv_timeout(Duration::from_millis(250)) {
            Ok(observation) => observation,
            Err(crossbeam::channel::RecvTimeoutError::Timeout) => continue,
            Err(crossbeam::channel::RecvTimeoutError::Disconnected) => return,
        };

        let applied_event_delivery_ids = state
            .read()
            .map(|state| state.applied_event_delivery_ids.clone())
            .unwrap_or_default();
        let applied_death_link_delivery_ids = state
            .read()
            .map(|state| state.applied_death_link_delivery_ids.clone())
            .unwrap_or_default();
        // The seed's shard checks from its regulation, plus any check the
        // found-list credited with a shard (covers checks whose item lot the
        // regulation reading couldn't find).
        let shard_check_flags = state
            .read()
            .map(|state| {
                let mut flags = state.shard_checks.clone().unwrap_or_default();
                for &flag in &state.found_shard_checks {
                    if !flags.contains(&flag) {
                        flags.push(flag);
                    }
                }
                flags
            })
            .unwrap_or_default();
        // Anticheat findings, if they've changed since the website last took them.
        let pending_integrity: Option<(IntegrityReport, u64)> =
            state.read().ok().and_then(|state| {
                (state.integrity_revision != sent_integrity_revision)
                    .then(|| (state.integrity.clone(), state.integrity_revision))
            });
        let request = SnapshotRequest {
            version: 1,
            action: "snapshot",
            assignment_id: &settings.assignment_id,
            seed_id: &settings.seed_id,
            character_key: &observation.character_key,
            character_started_here: observation.character_started_here,
            active_event_flags: &observation.active_event_flags,
            active_check_flags: &observation.active_boss_flags,
            active_mirror_flags: &observation.active_mirror_flags,
            current_igt_ms: observation.current_igt_ms,
            death_count: observation.death_count,
            check_count: observation.check_count,
            shard_count: observation.shard_count,
            shard_check_flags: &shard_check_flags,
            applied_event_delivery_ids: &applied_event_delivery_ids,
            applied_death_link_delivery_ids: &applied_death_link_delivery_ids,
            integrity: pending_integrity.as_ref().map(|(report, _)| report),
        };
        let response = client
            .post(&settings.api_url)
            .bearer_auth(&settings.assignment_token)
            .json(&request)
            .send()
            .and_then(|response| response.error_for_status())
            .and_then(|response| response.json::<SnapshotResponse>());

        match response {
            Ok(response) => {
                last_error_log = None;
                if let Some((_, revision)) = &pending_integrity {
                    sent_integrity_revision = *revision;
                }
                if let Ok(mut state) = state.write() {
                    state.site_connected = Some(true);
                    state.wrong_character = false;
                    if !observation.character_started_here {
                        // It took a character we didn't know: remember it.
                        state.accepted_character =
                            Some((observation.character_key.clone(), response.character_key));
                    }
                    state
                        .applied_event_delivery_ids
                        .retain(|delivery_id| !applied_event_delivery_ids.contains(delivery_id));
                    state.applied_death_link_delivery_ids.retain(|delivery_id| {
                        !applied_death_link_delivery_ids.contains(delivery_id)
                    });
                    state.player_check_count = response.player_check_count;
                    state.team_unique_check_count = response.team_unique_check_count;
                    state.player_shard_count = response.player_shard_count;
                    state.team_unique_shard_count = response.team_unique_shard_count;
                    state.player_great_rune_count = response.player_great_rune_count;
                    state.team_unique_great_rune_count = response.team_unique_great_rune_count;
                    state.required_unique_shards = response.required_unique_shards;
                    state.shard_requirement_met = response.shard_requirement_met;
                    state.required_unique_great_runes = response.required_unique_great_runes;
                    state.great_rune_requirement_met = response.great_rune_requirement_met;
                    state.victory_flag_reached = response.victory_flag_reached;
                    state.finish_requirements_met = response.finish_requirements_met;
                    state.player_finish_igt_ms = response.player_finish_igt_ms;
                    state.teammate_current_igt_ms = response.teammate_current_igt_ms;
                    state.teammate_finish_igt_ms = response.teammate_finish_igt_ms;
                    state.team_finished = response.team_finished;
                    state.combined_finish_igt_ms = response.combined_finish_igt_ms;
                    state.combined_current_igt_ms = response.combined_current_igt_ms;
                    state.combined_check_count = response.combined_check_count;
                    state.combined_death_count = response.combined_death_count;
                    state.teammate_check_flags = response.teammate_check_flags;
                    state.teammate_shard_flags = response.teammate_shard_flags;
                    state.solo_run = response.solo_run;
                    was_playing |= response.player_finish_igt_ms.is_none();
                    let medal = response.medal.as_ref().and_then(MedalReply::earned);
                    if medal != state.medal {
                        state.medal = medal;
                        state.medal_earned_at =
                            (medal.is_some() && was_playing).then(Instant::now);
                    }
                    for delivery in response.event_flag_deliveries {
                        if delivery.event_flag >= 0
                            && !state
                                .pending_event_flags
                                .iter()
                                .any(|pending| pending.delivery_id == delivery.delivery_id)
                        {
                            state.pending_event_flags.push(
                                crate::overlay::data::PendingEventFlag {
                                    delivery_id: delivery.delivery_id,
                                    event_flag: delivery.event_flag,
                                },
                            );
                        }
                    }
                    state.pending_death_links =
                        if settings.death_link_enabled && state.player_finish_igt_ms.is_none() {
                            response
                                .death_link_deliveries
                                .into_iter()
                                .map(|delivery| crate::overlay::data::PendingDeathLink {
                                    delivery_id: delivery.delivery_id,
                                })
                                .collect()
                        } else {
                            Vec::new()
                        };
                }
            }
            Err(error) => {
                // 412 = the website is there, but this character isn't from this run.
                let wrong_character = error
                    .status()
                    .is_some_and(|status| status.as_u16() == 412);
                if let Ok(mut state) = state.write() {
                    state.site_connected = Some(wrong_character);
                    state.wrong_character = wrong_character;
                }
                let should_log = last_error_log
                    .is_none_or(|logged_at| logged_at.elapsed() >= ERROR_LOG_INTERVAL);
                if should_log {
                    debug_log!("[hfam_telemetry] Snapshot upload failed: {error}");
                    last_error_log = Some(Instant::now());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CollectibleDisplayMode, CompetitionFile, DEFAULT_DEATH_LINK_REBOUND_SECONDS,
        ManifestEventFlagMirror, ManifestResponse, ManifestShard, MedalReply, PlayerSettings,
        SnapshotResponse, apply_manifest, retry_delay, validate_settings,
    };
    use crate::overlay::medal::{EarnedMedal, Medal};

    #[test]
    fn reads_the_medal_and_ignores_ones_it_does_not_know() {
        let read = |json: &str| serde_json::from_str::<MedalReply>(json).unwrap().earned();
        assert_eq!(
            read(r#"{"finisher": 1, "medal": "gold"}"#),
            Some(EarnedMedal {
                medal: Medal::Gold,
                first_finisher: true
            })
        );
        assert_eq!(
            read(r#"{"finisher": 2, "medal": "author"}"#),
            Some(EarnedMedal {
                medal: Medal::Author,
                first_finisher: false
            })
        );
        assert_eq!(read(r#"{"finisher": 1, "medal": "platinum"}"#), None);
        assert_eq!(read("{}"), None);
    }

    #[test]
    fn reads_the_settings_from_the_website() {
        let read = |json: &str| serde_json::from_str::<PlayerSettings>(json).unwrap();
        let settings = read(r#"{"showFps": true, "language": "fr"}"#);
        assert!(settings.show_fps);
        assert_eq!(settings.language.as_deref(), Some("fr"));
        assert_eq!(read("{}"), PlayerSettings::default());
        // Settings added to the website later must not break this overlay.
        assert!(!read(r#"{"somethingNew": 5}"#).show_fps);
    }

    #[test]
    fn retries_quickly_then_every_thirty_seconds() {
        let seconds: Vec<u64> = (1..=7)
            .map(|attempt| retry_delay(attempt).as_secs())
            .collect();
        assert_eq!(seconds, [2, 5, 10, 20, 30, 30, 30]);
    }

    #[test]
    fn accepts_database_event_delivery_field_names() {
        let response: SnapshotResponse = serde_json::from_str(
            r#"{
                "playerCheckCount": 0,
                "teamUniqueCheckCount": 0,
                "playerShardCount": 0,
                "teamUniqueShardCount": 0,
                "playerGreatRuneCount": 1,
                "teamUniqueGreatRuneCount": 2,
                "requiredUniqueShards": null,
                "shardRequirementMet": true,
                "requiredUniqueGreatRunes": 2,
                "greatRuneRequirementMet": true,
                "victoryFlagReached": false,
                "finishRequirementsMet": false,
                "playerFinishIgtMs": null,
                "teammateCurrentIgtMs": 495667,
                "teammateFinishIgtMs": null,
                "teamFinished": false,
                "combinedFinishIgtMs": null,
                "combinedCurrentIgtMs": 934331,
                "combinedCheckCount": 0,
                "combinedDeathCount": 5,
                "eventFlagDeliveries": [{
                    "delivery_id": "81218a38-7e69-459a-84fe-9526936b0da1",
                    "event_flag": 1033640001
                }],
                "deathLinkDeliveries": [{
                    "deliveryId": "b01773fd-590f-4a99-8137-3df494aab540",
                    "speffectId": 102350
                }]
            }"#,
        )
        .unwrap();

        assert_eq!(response.combined_death_count, Some(5));
        assert!(response.medal.is_none());
        assert_eq!(response.player_great_rune_count, 1);
        assert_eq!(response.team_unique_great_rune_count, 2);
        assert_eq!(response.required_unique_great_runes, Some(2));
        assert!(response.great_rune_requirement_met);
        assert_eq!(response.event_flag_deliveries.len(), 1);
        assert_eq!(response.event_flag_deliveries[0].event_flag, 1_033_640_001);
        assert_eq!(response.death_link_deliveries.len(), 1);
        assert_eq!(
            response.death_link_deliveries[0].delivery_id,
            "b01773fd-590f-4a99-8137-3df494aab540"
        );
    }

    #[test]
    fn parses_flag_free_competition_config() {
        let source = r#"
[competition]
api_url = "https://example.supabase.co/functions/v1/absoloot-telemetry"
assignment_id = "assignment"
assignment_token = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
seed_id = "seed"
"#;
        let file: CompetitionFile = toml::from_str(source).unwrap();
        let settings = validate_settings(file.competition).unwrap();
        assert!(settings.shard_event_flags.is_empty());
        assert!(settings.great_rune_event_flags.is_empty());
    }

    #[test]
    fn applies_and_normalizes_private_manifest() {
        let source = r#"
[competition]
api_url = "https://example.supabase.co/functions/v1/absoloot-telemetry"
assignment_id = "assignment"
assignment_token = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
seed_id = "seed"
"#;
        let file: CompetitionFile = toml::from_str(source).unwrap();
        let settings = validate_settings(file.competition).unwrap();
        let resolved = apply_manifest(
            settings,
            ManifestResponse {
                version: 1,
                seed_id: "seed".to_string(),
                race_kind: Some("practice".to_string()),
                win_condition_flag: 20_010_800,
                required_unique_shards: Some(17),
                required_unique_great_runes: Some(2),
                collectible_display_mode: CollectibleDisplayMode::Both,
                death_link_enabled: true,
                death_link_rebound_seconds: DEFAULT_DEATH_LINK_REBOUND_SECONDS,
                player_settings: Some(PlayerSettings {
                    show_fps: true,
                    language: Some("fr".to_string()),
                }),
                event_flag_mirrors: vec![ManifestEventFlagMirror {
                    source_event_flag: 10_043_289,
                    target_event_flag: 342_432,
                }],
                shard_flags: vec![
                    ManifestShard { event_flag: 3 },
                    ManifestShard { event_flag: 1 },
                    ManifestShard { event_flag: 3 },
                ],
                great_rune_flags: vec![
                    ManifestShard { event_flag: 8 },
                    ManifestShard { event_flag: 7 },
                    ManifestShard { event_flag: 8 },
                ],
            },
        )
        .unwrap();

        assert!(resolved.is_practice && resolved.player.show_fps);
        assert_eq!(resolved.win_condition_flag, 20_010_800);
        assert_eq!(resolved.required_unique_shards, Some(17));
        assert_eq!(resolved.required_unique_great_runes, Some(2));
        assert_eq!(
            resolved.collectible_display_mode,
            CollectibleDisplayMode::Both
        );
        assert_eq!(resolved.shard_event_flags, [1, 3]);
        assert_eq!(resolved.great_rune_event_flags, [7, 8]);
        assert_eq!(resolved.event_flag_mirrors.len(), 1);
        assert_eq!(resolved.event_flag_mirrors[0].source_event_flag, 10_043_289);
        assert_eq!(resolved.event_flag_mirrors[0].target_event_flag, 342_432);
        assert!(resolved.death_link_enabled);
        assert_eq!(resolved.death_link_rebound_seconds, 30);
    }

    #[test]
    fn rejects_insecure_remote_urls_and_overlapping_flags() {
        let source = r#"
[competition]
api_url = "http://example.com/telemetry"
assignment_id = "assignment"
assignment_token = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
seed_id = "seed"
win_condition_flag = 10
shard_event_flags = [10]
great_rune_event_flags = [11]
"#;
        let file: CompetitionFile = toml::from_str(source).unwrap();
        assert!(validate_settings(file.competition).is_err());
    }

    #[test]
    fn rejects_flags_shared_by_shards_and_great_runes() {
        let source = r#"
[competition]
api_url = "https://example.supabase.co/functions/v1/absoloot-telemetry"
assignment_id = "assignment"
assignment_token = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
seed_id = "seed"
win_condition_flag = 10
shard_event_flags = [20]
great_rune_event_flags = [20]
"#;
        let file: CompetitionFile = toml::from_str(source).unwrap();
        assert!(validate_settings(file.competition).is_err());
    }
}