use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
    time::{Duration, Instant, SystemTime},
};

use crate::er::location::BossFight;
use crate::er::location::block_parts;
use crate::overlay::style::{
    HudFileConfig, IgniteConfig, MessagesFileConfig, PenaltyFileConfig, SpeedFileConfig, SummaryFileConfig, TimerMode,
    TorrentFileConfig, VictoryConfig, VictoryMode,
};

#[derive(Clone, Debug)]
pub struct RuntimeConfig {
    pub common: CommonConfig,
    pub input: InputConfig,
    pub style: StyleConfig,
    pub boss: BossConfig,
    pub overlay: OverlayConfig,
    pub timer: TimerSettings,
    pub victory: VictoryCondition,
    pub torrent: TorrentConfig,
    pub hud: HudConfig,
    pub summary: SummaryConfig,
    pub speed: SpeedConfig,
    pub penalty: PenaltyConfig,
    pub messages: MessagesConfig,
}

#[derive(Clone, Debug)]
pub struct CommonConfig {
    pub console: bool,
    pub font: Option<String>,
    pub font_size: f32,
    pub font_scale: f32,
    pub charset: String,
    pub language: String,
}

#[derive(Clone, Debug, Default)]
pub struct InputConfig {
    pub unload: Option<String>,
    pub toggle_full_mode: Option<String>,
    pub click_action: Option<String>,
    /// Switches the open checks menu between the list and the summary.
    pub toggle_summary: Option<String>,
    /// Turns the faster game speed on and off. No key by default.
    pub toggle_speed: Option<String>,
}

#[derive(Clone, Debug)]
pub struct StyleConfig {
    pub text_color: [u8; 4],
    pub check_mark_color: [u8; 4],
    pub bg_color: [u8; 4],
    pub border_color: [u8; 4],
    pub button_color: [u8; 4],
    pub button_hover_color: [u8; 4],
    pub button_press_color: [u8; 4],
    pub node_color: [u8; 4],
    pub node_hover_color: [u8; 4],
    pub node_press_color: [u8; 4],
    pub scroll_bg_color: [u8; 4],
    pub scroll_color: [u8; 4],
    pub scroll_hover_color: [u8; 4],
    pub scroll_press_color: [u8; 4],
    pub border_width: f32,
    pub rounding: f32,
    pub panel_pos: [f32; 2],
    pub panel_dim: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct BossConfig {
    pub data_file: String,
}

#[derive(Clone, Debug)]
pub struct OverlayConfig {
    pub display_text: String,
    /// Fixed compact-window width in pixels. `None` preserves content sizing.
    pub closed_width: Option<f32>,
    /// Fixed compact-window height in pixels. `None` preserves content sizing.
    pub closed_height: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimerSettings {
    pub mode: TimerMode,
    pub prep_minutes: u32,
    pub timer_minutes: u32,
}

/// Which corner of the screen the Torrent icon sits in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScreenCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl ScreenCorner {
    fn parse(text: &str) -> Result<Self, String> {
        match text.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "top-left" => Ok(Self::TopLeft),
            "top-right" => Ok(Self::TopRight),
            "bottom-left" => Ok(Self::BottomLeft),
            "bottom-right" => Ok(Self::BottomRight),
            other => Err(format!(
                "Corner \"{other}\" must be top-left, top-right, bottom-left or bottom-right"
            )),
        }
    }
}

/// One entry of `[torrent].maps`: a map name or the start of one.
/// "m21" matches every m21_.. map, "m21_01" every m21_01_.. map, and
/// "m21_01_00_00" exactly that map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapPattern {
    parts: Vec<u8>,
}

impl MapPattern {
    pub fn parse(text: &str) -> Result<Self, String> {
        let invalid = || {
            format!("Torrent map \"{text}\" must look like m21, m21_01, m21_01_00 or m21_01_00_00")
        };
        let trimmed = text.trim().to_ascii_lowercase();
        let digits = trimmed.strip_prefix('m').ok_or_else(invalid)?;
        let parts = digits
            .split('_')
            .map(|part| {
                if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(invalid());
                }
                part.parse::<u8>().map_err(|_| invalid())
            })
            .collect::<Result<Vec<u8>, String>>()?;
        if parts.is_empty() || parts.len() > 4 {
            return Err(invalid());
        }
        Ok(Self { parts })
    }

    /// True when the block starts with this pattern's parts.
    pub fn matches(&self, block_id: i32) -> bool {
        let actual = block_parts(block_id);
        self.parts
            .iter()
            .zip(actual.iter())
            .all(|(wanted, have)| wanted == have)
    }
}

/// The event flag the HFaM seeds turn on while you're in an area where the
/// mod enables Torrent (and vanilla doesn't).
pub const TORRENT_FLAG: i32 = 1_056_458_990;

/// What decides when the Torrent icon shows (`[torrent] show_when`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TorrentTrigger {
    /// "flag": while the event flag `[torrent] flag` is on. The default.
    #[default]
    Flag,
    /// "maps": the original rule, kept for reference: while on one of the
    /// `maps`, or during one of the `boss_entity_ids` / `boss_npc_ids` fights.
    MapsAndBosses,
}

impl TorrentTrigger {
    fn parse(text: &str) -> Result<Self, String> {
        match text.trim().to_ascii_lowercase().as_str() {
            "flag" => Ok(Self::Flag),
            "maps" => Ok(Self::MapsAndBosses),
            other => Err(format!(
                "[torrent] show_when \"{other}\" must be \"flag\" or \"maps\""
            )),
        }
    }
}

/// The validated `[torrent]` settings.
#[derive(Clone, Debug, PartialEq)]
pub struct TorrentConfig {
    /// PNG file inside the `data` folder. `None` = no icon.
    pub icon: Option<String>,
    /// What decides when the icon shows.
    pub show_when: TorrentTrigger,
    /// With show_when = flag: the event flag that shows the icon.
    pub flag: i32,
    /// With show_when = maps: maps where the icon shows.
    pub maps: Vec<MapPattern>,
    /// Boss fights (by the boss's entity ID) during which the icon shows.
    pub boss_entity_ids: Vec<u32>,
    /// Boss fights (by the boss's NpcParam ID) during which the icon shows.
    pub boss_npc_ids: Vec<u32>,
    pub corner: ScreenCorner,
    /// Icon height in pixels on a 1080p screen (scaled for other resolutions).
    pub size: f32,
    /// Distance from the screen edges, [sideways, up/down], in 1080p pixels.
    pub margin: [f32; 2],
    /// 0.0 = invisible, 1.0 = solid.
    pub opacity: f32,
    /// Shows the current map name in the icon's corner (for testing).
    pub show_map_name: bool,
    /// Shows the active boss fight's IDs in the icon's corner (for testing).
    pub show_boss_ids: bool,
}

impl Default for TorrentConfig {
    fn default() -> Self {
        Self {
            icon: None,
            show_when: TorrentTrigger::Flag,
            flag: TORRENT_FLAG,
            maps: Vec::new(),
            boss_entity_ids: Vec::new(),
            boss_npc_ids: Vec::new(),
            // Just above the game's summoning-monument icon (left edge, a
            // little below the middle): its top is at y = 588 on a 1080p
            // screen and its centre at x = 72, so a 64 px icon goes at x = 40,
            // bottom at y = 582.
            corner: ScreenCorner::BottomLeft,
            size: 64.0,
            margin: [40.0, 498.0],
            opacity: 0.5,
            show_map_name: false,
            show_boss_ids: false,
        }
    }
}

impl TorrentConfig {
    /// Should the icon show? `flag_on` is the `[torrent] flag` event flag
    /// (None while loading, or when show_when isn't "flag").
    pub fn shows_icon(
        &self,
        flag_on: Option<bool>,
        block_id: Option<i32>,
        boss_fight: Option<BossFight>,
    ) -> bool {
        match self.show_when {
            TorrentTrigger::Flag => flag_on == Some(true),
            TorrentTrigger::MapsAndBosses => self.shows_icon_on_map_or_boss(block_id, boss_fight),
        }
    }

    /// The original rule, kept for reference (show_when = "maps"): yes when
    /// the player is on one of the listed maps, or one of the listed boss
    /// fights is in progress.
    pub fn shows_icon_on_map_or_boss(
        &self,
        block_id: Option<i32>,
        boss_fight: Option<BossFight>,
    ) -> bool {
        let on_listed_map = block_id.is_some_and(|id| self.maps.iter().any(|map| map.matches(id)));
        let in_listed_fight = boss_fight.is_some_and(|fight| {
            self.boss_entity_ids.contains(&fight.entity_id)
                || self.boss_npc_ids.contains(&fight.npc_param_id)
        });
        on_listed_map || in_listed_fight
    }
}

fn validate_torrent(file: TorrentFileConfig) -> Result<TorrentConfig, String> {
    let defaults = TorrentConfig::default();
    Ok(TorrentConfig {
        icon: file.icon.filter(|icon| !icon.trim().is_empty()),
        show_when: match file.show_when {
            Some(text) => TorrentTrigger::parse(&text)?,
            None => defaults.show_when,
        },
        flag: match file.flag {
            Some(flag) if flag > 0 => flag,
            Some(flag) => return Err(format!("[torrent] flag must be positive, got {flag}")),
            None => defaults.flag,
        },
        maps: file
            .maps
            .unwrap_or_default()
            .iter()
            .map(|map| MapPattern::parse(map))
            .collect::<Result<Vec<_>, _>>()?,
        boss_entity_ids: file.boss_entity_ids.unwrap_or_default(),
        boss_npc_ids: file.boss_npc_ids.unwrap_or_default(),
        corner: match file.corner {
            Some(corner) => ScreenCorner::parse(&corner)?,
            None => defaults.corner,
        },
        size: file.size.unwrap_or(defaults.size).clamp(8.0, 512.0),
        margin: file
            .margin
            .unwrap_or(defaults.margin)
            .map(|value| value.clamp(0.0, 2000.0)),
        opacity: file.opacity.unwrap_or(defaults.opacity).clamp(0.0, 1.0),
        show_map_name: file.show_map_name.unwrap_or(false),
        show_boss_ids: file.show_boss_ids.unwrap_or(false),
    })
}

/// The validated `[hud]` settings. Colours are 0.0-1.0 RGB.
#[derive(Clone, Debug, PartialEq)]
pub struct HudConfig {
    pub corner: ScreenCorner,
    /// Distance from the screen edges, [sideways, up/down], in 1080p pixels.
    /// [0, 0] = tucked right into the corner (the border then runs off-screen there).
    pub margin: [f32; 2],
    /// 1.0 = the designed size; 1.2 = 20% bigger.
    pub scale: f32,
    /// PNG in the `data` folder shown at the top left of the panel. `None` = no logo.
    pub logo: Option<String>,
    /// How see-through the dark panel is: 0.0 = invisible, 1.0 = solid.
    pub panel_opacity: f32,
    pub label_color: [f32; 3],
    pub value_color: [f32; 3],
    /// Your IGT turns this colour once you've finished.
    pub finished_color: [f32; 3],
}

fn rgb(color: [u8; 3]) -> [f32; 3] {
    color.map(|channel| f32::from(channel) / 255.0)
}

impl Default for HudConfig {
    fn default() -> Self {
        Self {
            corner: ScreenCorner::TopRight,
            margin: [12.0, 12.0],
            scale: 1.0,
            logo: Some("logo.png".to_string()),
            panel_opacity: 0.74,
            label_color: rgb([217, 180, 101]),
            value_color: rgb([244, 240, 230]),
            finished_color: rgb([242, 201, 106]),
        }
    }
}

fn validate_hud(file: HudFileConfig) -> Result<HudConfig, String> {
    let defaults = HudConfig::default();
    Ok(HudConfig {
        corner: match file.corner {
            Some(corner) => ScreenCorner::parse(&corner)?,
            None => defaults.corner,
        },
        margin: file
            .margin
            .unwrap_or(defaults.margin)
            .map(|value| value.clamp(0.0, 2000.0)),
        scale: file.scale.unwrap_or(defaults.scale).clamp(0.4, 3.0),
        logo: match file.logo {
            Some(logo) if logo.trim().is_empty() => None,
            Some(logo) => Some(logo),
            None => defaults.logo,
        },
        panel_opacity: file
            .panel_opacity
            .unwrap_or(defaults.panel_opacity)
            .clamp(0.0, 1.0),
        label_color: file.label_color.map(rgb).unwrap_or(defaults.label_color),
        value_color: file.value_color.map(rgb).unwrap_or(defaults.value_color),
        finished_color: file
            .finished_color
            .map(rgb)
            .unwrap_or(defaults.finished_color),
    })
}

/// The validated `[summary]` settings: how the overlay knows you have O Mother.
/// Either is enough; with neither, the summary says O Mother isn't set up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SummaryConfig {
    /// An event flag that turns on when O Mother is picked up.
    pub o_mother_flag: Option<i32>,
    /// A goods item ID that's in your inventory once you have O Mother.
    pub o_mother_item_id: Option<i32>,
    /// Writes every new goods item to the console, to find an item's ID.
    pub log_new_items: bool,
}

impl SummaryConfig {
    pub fn o_mother_set_up(&self) -> bool {
        self.o_mother_flag.is_some() || self.o_mother_item_id.is_some()
    }
}

fn validate_summary(file: SummaryFileConfig) -> Result<SummaryConfig, String> {
    // 0 (or leaving it out) means "not used".
    let id = |value: Option<i32>, name: &str| match value {
        None | Some(0) => Ok(None),
        Some(id) if id > 0 => Ok(Some(id)),
        Some(id) => Err(format!(
            "[summary] {name} must be a positive number, got {id}"
        )),
    };
    Ok(SummaryConfig {
        o_mother_flag: id(file.o_mother_flag, "o_mother_flag")?,
        o_mother_item_id: id(file.o_mother_item_id, "o_mother_item_id")?,
        log_new_items: file.log_new_items.unwrap_or(false),
    })
}

/// The validated `[speed]` settings: what `[input] toggle_speed` switches to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeedConfig {
    /// The faster speed: 2.0 = twice as fast.
    pub multiplier: f32,
    /// False = the key only works without an overlay file (practice seeds).
    pub allow_in_races: bool,
}

impl Default for SpeedConfig {
    fn default() -> Self {
        Self {
            multiplier: 2.0,
            allow_in_races: false,
        }
    }
}

fn validate_speed(file: SpeedFileConfig) -> Result<SpeedConfig, String> {
    let defaults = SpeedConfig::default();
    let multiplier = file.multiplier.unwrap_or(defaults.multiplier);
    if !multiplier.is_finite() {
        return Err("[speed] multiplier must be a number".to_string());
    }
    Ok(SpeedConfig {
        multiplier: multiplier.clamp(0.1, 10.0),
        allow_in_races: file.allow_in_races.unwrap_or(defaults.allow_in_races),
    })
}

/// The validated `[penalty]` settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PenaltyConfig {
    /// Added to your in-game time for each quit-out. 0 = no penalty.
    pub quit_out_ms: u32,
}

impl Default for PenaltyConfig {
    fn default() -> Self {
        Self { quit_out_ms: 500 }
    }
}

fn validate_penalty(file: PenaltyFileConfig) -> Result<PenaltyConfig, String> {
    let seconds = file.quit_out_seconds.unwrap_or(0.5);
    if !seconds.is_finite() {
        return Err("[penalty] quit_out_seconds must be a number".to_string());
    }
    Ok(PenaltyConfig {
        quit_out_ms: (seconds.clamp(0.0, 60.0) * 1000.0).round() as u32,
    })
}

/// The validated `[messages]` settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessagesConfig {
    /// Turn event pop-ups that only need confirming into blinking messages (er/popups.rs).
    pub popups_to_blinking: bool,
}

impl Default for MessagesConfig {
    fn default() -> Self {
        Self { popups_to_blinking: true }
    }
}

fn validate_messages(file: MessagesFileConfig) -> MessagesConfig {
    MessagesConfig {
        popups_to_blinking: file.popups_to_blinking.unwrap_or(true),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum VictoryCondition {
    Checklist,
    BossIds(Vec<i32>),
    OneBoss(i32),
    #[default]
    None,
}

const CONFIG_POLL_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone)]
pub struct ConfigSnapshot {
    pub revision: u64,
    pub config: Option<Arc<RuntimeConfig>>,
}

pub type SharedConfig = Arc<RwLock<ConfigSnapshot>>;

pub struct ConfigManager {
    path: PathBuf,
    modified: Option<SystemTime>,
    next_check: Instant,
    shared: SharedConfig,
}

impl ConfigManager {
    pub fn new(path: PathBuf) -> (Self, Option<String>) {
        let (config, error) = match load_config(&path) {
            Ok(config) => (Some(Arc::new(config)), None),
            Err(error) => (None, Some(error)),
        };
        let modified = modified_time(&path);
        let shared = Arc::new(RwLock::new(ConfigSnapshot {
            revision: 0,
            config,
        }));
        (
            Self {
                path,
                modified,
                next_check: Instant::now() + CONFIG_POLL_INTERVAL,
                shared,
            },
            error,
        )
    }

    pub fn shared(&self) -> SharedConfig {
        self.shared.clone()
    }

    pub fn current(&self) -> Option<Arc<RuntimeConfig>> {
        self.shared.read().ok()?.config.clone()
    }

    /// Returns `Ok(true)` only after a changed file has parsed and been
    /// published. Invalid files leave the last known-good snapshot untouched.
    pub fn poll(&mut self, now: Instant) -> Result<bool, String> {
        if now < self.next_check {
            return Ok(false);
        }
        self.next_check = now + CONFIG_POLL_INTERVAL;
        let modified = modified_time(&self.path);
        if modified == self.modified {
            return Ok(false);
        }
        self.modified = modified;

        let config = Arc::new(load_config(&self.path)?);
        let mut shared = self
            .shared
            .write()
            .map_err(|_| "Configuration snapshot lock is poisoned".to_string())?;
        shared.revision = shared.revision.wrapping_add(1);
        shared.config = Some(config);
        Ok(true)
    }
}

fn load_config(path: &Path) -> Result<RuntimeConfig, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("Failed to read {}: {error}", path.display()))?;
    let file: IgniteConfig = toml::from_str(&contents)
        .map_err(|error| format!("Failed to parse {}: {error}", path.display()))?;
    RuntimeConfig::try_from(file)
        .map_err(|error| format!("Failed to validate {}: {error}", path.display()))
}

impl TryFrom<IgniteConfig> for RuntimeConfig {
    type Error = String;

    fn try_from(file: IgniteConfig) -> Result<Self, Self::Error> {
        let common = file.common.unwrap_or_default();
        let input = file.input.unwrap_or_default();
        let style = file.style.unwrap_or_default();
        let boss = file.boss.unwrap_or_default();
        let overlay = file.overlay.unwrap_or_default();
        let timer = file.timer;
        let victory = validate_victory(file.victory.unwrap_or_default())?;
        let torrent = validate_torrent(file.torrent.unwrap_or_default())?;
        let hud = validate_hud(file.hud.unwrap_or_default())?;
        let summary = validate_summary(file.summary.unwrap_or_default())?;
        let speed = validate_speed(file.speed.unwrap_or_default())?;
        let penalty = validate_penalty(file.penalty.unwrap_or_default())?;
        let messages = validate_messages(file.messages.unwrap_or_default());
        Ok(Self {
            common: CommonConfig {
                console: common.console.unwrap_or(false),
                font: common.font.filter(|font| !font.trim().is_empty()),
                font_size: common.font_size.unwrap_or(20.0).clamp(8.0, 128.0),
                font_scale: common.font_scale.unwrap_or(1.0).clamp(0.25, 4.0),
                charset: nonempty(common.charset, "engus"),
                language: nonempty(common.language, "engus"),
            },
            input: InputConfig {
                unload: input.unload,
                toggle_full_mode: input.toggle_full_mode,
                click_action: input.click_action,
                toggle_summary: input.toggle_summary,
                toggle_speed: input.toggle_speed,
            },
            style: StyleConfig {
                text_color: style.text_color.unwrap_or([255, 255, 255, 250]),
                check_mark_color: style.check_mark_color.unwrap_or([138, 43, 226, 230]),
                bg_color: style.bg_color.unwrap_or([18, 18, 30, 220]),
                border_color: style.border_color.unwrap_or([180, 0, 255, 180]),
                button_color: style.button_color.unwrap_or([30, 0, 60, 150]),
                button_hover_color: style.button_hover_color.unwrap_or([50, 50, 120, 170]),
                button_press_color: style.button_press_color.unwrap_or([70, 20, 120, 230]),
                node_color: style.node_color.unwrap_or([15, 15, 30, 160]),
                node_hover_color: style.node_hover_color.unwrap_or([45, 45, 90, 160]),
                node_press_color: style.node_press_color.unwrap_or([65, 25, 100, 180]),
                scroll_bg_color: style.scroll_bg_color.unwrap_or([20, 20, 40, 160]),
                scroll_color: style.scroll_color.unwrap_or([80, 80, 160, 160]),
                scroll_hover_color: style.scroll_hover_color.unwrap_or([100, 100, 200, 180]),
                scroll_press_color: style.scroll_press_color.unwrap_or([140, 100, 220, 200]),
                border_width: style.border_width.unwrap_or(1.0).max(0.0),
                rounding: style.rounding.unwrap_or(7.0).max(0.0),
                panel_pos: style.panel_pos.unwrap_or([-10.0, 10.0]),
                panel_dim: style
                    .panel_dim
                    .unwrap_or([0.15, 0.90])
                    .map(|value| value.clamp(0.05, 1.0)),
            },
            boss: BossConfig {
                data_file: nonempty(boss.data_file, "bosses.json"),
            },
            overlay: OverlayConfig {
                display_text: nonempty(
                    overlay.display_text,
                    crate::overlay::style::DEFAULT_DISPLAY_TEXT,
                ),
                closed_width: overlay.closed_width.map(|width| width.clamp(80.0, 4096.0)),
                closed_height: overlay
                    .closed_height
                    .map(|height| height.clamp(40.0, 4096.0)),
            },
            timer: TimerSettings {
                mode: timer.as_ref().map(|timer| timer.mode).unwrap_or_default(),
                prep_minutes: timer
                    .as_ref()
                    .and_then(|timer| timer.prep_minutes)
                    .unwrap_or(0),
                timer_minutes: timer
                    .as_ref()
                    .and_then(|timer| timer.timer_minutes)
                    .unwrap_or(0),
            },
            victory,
            torrent,
            hud,
            summary,
            speed,
            penalty,
            messages,
        })
    }
}

fn validate_flag_id(flag_id: i32) -> Result<i32, String> {
    (flag_id >= 0)
        .then_some(flag_id)
        .ok_or_else(|| format!("Victory event flag ID must be non-negative, got {flag_id}"))
}

fn validate_victory(config: VictoryConfig) -> Result<VictoryCondition, String> {
    match (config.mode, config.boss_ids, config.boss_id) {
        (VictoryMode::Checklist, None, None) => Ok(VictoryCondition::Checklist),
        (VictoryMode::BossIds, Some(mut ids), None) if !ids.is_empty() => {
            for id in &mut ids {
                *id = validate_flag_id(*id)?;
            }
            ids.sort_unstable();
            ids.dedup();
            Ok(VictoryCondition::BossIds(ids))
        }
        (VictoryMode::OneBoss, None, Some(id)) => {
            Ok(VictoryCondition::OneBoss(validate_flag_id(id)?))
        }
        (VictoryMode::None, None, None) => Ok(VictoryCondition::None),
        (mode, _, _) => Err(format!(
            "Victory mode {mode:?} has missing or contradictory boss ID fields"
        )),
    }
}

fn nonempty(value: Option<String>, fallback: &str) -> String {
    value
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

#[cfg(test)]
mod tests {
    use super::{RuntimeConfig, VictoryCondition};
    use crate::overlay::style::IgniteConfig;

    fn parse_runtime(source: &str) -> Result<RuntimeConfig, String> {
        let file: IgniteConfig = toml::from_str(source).map_err(|error| error.to_string())?;
        RuntimeConfig::try_from(file)
    }

    #[test]
    fn parses_all_victory_modes_and_defaults_to_none() {
        assert_eq!(parse_runtime("").unwrap().victory, VictoryCondition::None);
        assert_eq!(
            parse_runtime("[victory]\nmode = \"Checklist\"")
                .unwrap()
                .victory,
            VictoryCondition::Checklist
        );
        assert_eq!(
            parse_runtime("[victory]\nmode = \"BossIds\"\nboss_ids = [20, 10, 20]")
                .unwrap()
                .victory,
            VictoryCondition::BossIds(vec![10, 20])
        );
        assert_eq!(
            parse_runtime("[victory]\nmode = \"OneBoss\"\nboss_id = 19000800")
                .unwrap()
                .victory,
            VictoryCondition::OneBoss(19000800)
        );
        assert_eq!(
            parse_runtime("[victory]\nmode = \"None\"").unwrap().victory,
            VictoryCondition::None
        );
    }

    #[test]
    fn rejects_incomplete_contradictory_and_negative_victory_settings() {
        for source in [
            "[victory]\nmode = \"BossIds\"\nboss_ids = []",
            "[victory]\nmode = \"BossIds\"\nboss_ids = [1]\nboss_id = 2",
            "[victory]\nmode = \"OneBoss\"",
            "[victory]\nmode = \"OneBoss\"\nboss_id = -1",
            "[victory]\nmode = \"Checklist\"\nboss_id = 1",
            "[victory]\nmode = \"None\"\nboss_ids = [1]",
        ] {
            assert!(parse_runtime(source).is_err(), "accepted {source}");
        }
    }

    #[test]
    fn rejects_removed_freeze_on_boss_flag_setting() {
        assert!(parse_runtime("[timer]\nfreeze_on_boss_flag = 19000800").is_err());
    }

    #[test]
    fn parses_torrent_settings_and_matches_maps_and_boss_fights() {
        use super::{MapPattern, ScreenCorner, TorrentTrigger};
        use crate::er::location::BossFight;

        // Default: the flag decides, and maps don't matter.
        let none = parse_runtime("").expect("no torrent section");
        assert_eq!(none.torrent.show_when, TorrentTrigger::Flag);
        assert_eq!(none.torrent.flag, 1056458990);
        assert_eq!(none.torrent.corner, ScreenCorner::BottomLeft);
        assert_eq!(none.torrent.opacity, 0.5);
        assert!(none.torrent.shows_icon(Some(true), None, None));
        assert!(!none.torrent.shows_icon(Some(false), Some(21 << 24), None));
        assert!(!none.torrent.shows_icon(None, None, None));

        let other_flag = parse_runtime("[torrent]\nflag = 12345").expect("flag");
        assert_eq!(other_flag.torrent.flag, 12345);
        assert!(parse_runtime("[torrent]\nflag = -1").is_err());
        assert!(parse_runtime("[torrent]\nshow_when = \"always\"").is_err());

        // The original rule, still available with show_when = "maps".
        let config = parse_runtime(
            "[torrent]\nshow_when = \"maps\"\nicon = \"torrent.png\"\nmaps = [\"m21\", \"m28_00_00_00\", \"M60_44\"]\nboss_entity_ids = [2045440800]\nboss_npc_ids = [21000010]\ncorner = \"top_left\"\nopacity = 3",
        )
        .expect("torrent section");
        let torrent = &config.torrent;
        assert_eq!(torrent.show_when, TorrentTrigger::MapsAndBosses);
        assert_eq!(torrent.icon.as_deref(), Some("torrent.png"));
        assert_eq!(torrent.corner, ScreenCorner::TopLeft);
        assert_eq!(torrent.opacity, 1.0);
        let block = |a: i32, b: i32, c: i32, d: i32| Some((a << 24) | (b << 16) | (c << 8) | d);
        assert!(torrent.shows_icon(None, block(21, 1, 0, 0), None));
        assert!(!torrent.shows_icon(Some(true), None, None)); // the flag is ignored here
        assert!(torrent.shows_icon_on_map_or_boss(block(21, 1, 0, 0), None));
        assert!(torrent.shows_icon_on_map_or_boss(block(28, 0, 0, 0), None));
        assert!(!torrent.shows_icon_on_map_or_boss(block(28, 1, 0, 0), None));
        assert!(torrent.shows_icon_on_map_or_boss(block(60, 44, 36, 0), None));
        assert!(!torrent.shows_icon_on_map_or_boss(block(60, 45, 36, 0), None));
        assert!(!torrent.shows_icon_on_map_or_boss(None, None));

        let fight = |entity_id, npc_param_id| {
            Some(BossFight {
                entity_id,
                npc_param_id,
            })
        };
        assert!(torrent.shows_icon_on_map_or_boss(None, fight(2045440800, 1)));
        assert!(torrent.shows_icon_on_map_or_boss(block(10, 0, 0, 0), fight(5, 21000010)));
        assert!(!torrent.shows_icon_on_map_or_boss(block(10, 0, 0, 0), fight(5, 6)));

        for bad in ["21", "m", "m21_", "m21_01_00_00_00", "m300", "m2a"] {
            assert!(MapPattern::parse(bad).is_err(), "accepted {bad}");
        }
        assert!(parse_runtime("[torrent]\ncorner = \"middle\"").is_err());
        assert!(parse_runtime("[torrent]\nareas = [\"m21\"]").is_err());
    }

    #[test]
    fn parses_hud_settings_with_defaults() {
        use super::ScreenCorner;

        let defaults = parse_runtime("").expect("no hud section");
        assert_eq!(defaults.hud.corner, ScreenCorner::TopRight);
        assert_eq!(defaults.hud.margin, [12.0, 12.0]);
        assert_eq!(defaults.hud.logo.as_deref(), Some("logo.png"));

        let custom = parse_runtime(
            "[hud]\ncorner = \"bottom-left\"\nmargin = [20, 30]\nscale = 9\nlogo = \"\"\npanel_opacity = 0.5\nlabel_color = [255, 0, 0]",
        )
        .expect("hud section");
        assert_eq!(custom.hud.corner, ScreenCorner::BottomLeft);
        assert_eq!(custom.hud.margin, [20.0, 30.0]);
        assert_eq!(custom.hud.scale, 3.0);
        assert_eq!(custom.hud.logo, None);
        assert_eq!(custom.hud.panel_opacity, 0.5);
        assert_eq!(custom.hud.label_color, [1.0, 0.0, 0.0]);

        assert!(parse_runtime("[hud]\ncorner = \"middle\"").is_err());
        assert!(parse_runtime("[hud]\nposition = [0, 0]").is_err());
    }

    #[test]
    fn parses_the_summary_section() {
        let none = parse_runtime("").expect("no summary section");
        assert!(!none.summary.o_mother_set_up());
        assert_eq!(none.input.toggle_summary, None);

        let flag = parse_runtime("[summary]\no_mother_flag = 2049430500\no_mother_item_id = 0")
            .expect("summary with a flag");
        assert_eq!(flag.summary.o_mother_flag, Some(2049430500));
        assert_eq!(flag.summary.o_mother_item_id, None);
        assert!(flag.summary.o_mother_set_up());

        let keys = parse_runtime("[input]\ntoggle_summary = \"0\"").expect("summary key");
        assert_eq!(keys.input.toggle_summary.as_deref(), Some("0"));

        let logging = parse_runtime("[summary]\nlog_new_items = true").expect("item logging");
        assert!(logging.summary.log_new_items);
        assert!(!logging.summary.o_mother_set_up());

        assert!(parse_runtime("[summary]\no_mother_flag = -5").is_err());
        assert!(parse_runtime("[summary]\nmother = 1").is_err());
    }

    #[test]
    fn parses_speed_and_penalty() {
        let defaults = parse_runtime("").expect("defaults");
        assert_eq!(defaults.input.toggle_speed, None);
        assert_eq!(defaults.speed.multiplier, 2.0);
        assert!(!defaults.speed.allow_in_races);
        assert_eq!(defaults.penalty.quit_out_ms, 500);

        let custom = parse_runtime(
            "[input]\ntoggle_speed = \"F5\"\n[speed]\nmultiplier = 50\nallow_in_races = true\n[penalty]\nquit_out_seconds = 2",
        )
        .expect("custom");
        assert_eq!(custom.input.toggle_speed.as_deref(), Some("F5"));
        assert_eq!(custom.speed.multiplier, 10.0);
        assert!(custom.speed.allow_in_races);
        assert_eq!(custom.penalty.quit_out_ms, 2000);

        let off = parse_runtime("[penalty]\nquit_out_seconds = 0").expect("no penalty");
        assert_eq!(off.penalty.quit_out_ms, 0);
        assert!(parse_runtime("[speed]\nturbo = true").is_err());
    }

    #[test]
    fn popups_to_blinking_is_on_unless_turned_off() {
        assert!(parse_runtime("").expect("defaults").messages.popups_to_blinking);
        let off = parse_runtime("[messages]\npopups_to_blinking = false").expect("off");
        assert!(!off.messages.popups_to_blinking);
        assert!(parse_runtime("[messages]\nblink = true").is_err());
    }

    #[test]
    fn parses_and_clamps_compact_window_dimensions() {
        let minimum = parse_runtime("[overlay]\nclosed_width = 10\nclosed_height = 10")
            .expect("minimum compact dimensions");
        assert_eq!(minimum.overlay.closed_width, Some(80.0));
        assert_eq!(minimum.overlay.closed_height, Some(40.0));

        let maximum = parse_runtime("[overlay]\nclosed_width = 10000\nclosed_height = 10000")
            .expect("maximum compact dimensions");
        assert_eq!(maximum.overlay.closed_width, Some(4096.0));
        assert_eq!(maximum.overlay.closed_height, Some(4096.0));

        let automatic = parse_runtime("").expect("automatic compact dimensions");
        assert_eq!(automatic.overlay.closed_width, None);
        assert_eq!(automatic.overlay.closed_height, None);
    }
}