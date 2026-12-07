use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
    time::{Duration, Instant, SystemTime},
};

use crate::er::location::BossFight;
use crate::er::location::block_parts;
use crate::overlay::style::{
    HudFileConfig, IgniteConfig, TimerMode, TorrentFileConfig, VictoryConfig, VictoryMode,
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

/// The validated `[torrent]` settings.
#[derive(Clone, Debug, PartialEq)]
pub struct TorrentConfig {
    /// PNG file inside the `data` folder. `None` = no icon.
    pub icon: Option<String>,
    /// Maps where the icon shows.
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
            maps: Vec::new(),
            boss_entity_ids: Vec::new(),
            boss_npc_ids: Vec::new(),
            corner: ScreenCorner::default(),
            size: 64.0,
            margin: [24.0, 24.0],
            opacity: 1.0,
            show_map_name: false,
            show_boss_ids: false,
        }
    }
}

impl TorrentConfig {
    /// Should the icon show? Yes when the player is on one of the listed maps,
    /// or one of the listed boss fights is in progress.
    pub fn shows_icon(&self, block_id: Option<i32>, boss_fight: Option<BossFight>) -> bool {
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
        use super::{MapPattern, ScreenCorner};
        use crate::er::location::BossFight;

        let none = parse_runtime("").expect("no torrent section");
        assert!(none.torrent.maps.is_empty());
        assert!(!none.torrent.shows_icon(Some(21 << 24), None));

        let config = parse_runtime(
            "[torrent]\nicon = \"torrent.png\"\nmaps = [\"m21\", \"m28_00_00_00\", \"M60_44\"]\nboss_entity_ids = [2045440800]\nboss_npc_ids = [21000010]\ncorner = \"top_left\"\nopacity = 3",
        )
        .expect("torrent section");
        let torrent = &config.torrent;
        assert_eq!(torrent.icon.as_deref(), Some("torrent.png"));
        assert_eq!(torrent.corner, ScreenCorner::TopLeft);
        assert_eq!(torrent.opacity, 1.0);
        let block = |a: i32, b: i32, c: i32, d: i32| Some((a << 24) | (b << 16) | (c << 8) | d);
        assert!(torrent.shows_icon(block(21, 1, 0, 0), None));
        assert!(torrent.shows_icon(block(28, 0, 0, 0), None));
        assert!(!torrent.shows_icon(block(28, 1, 0, 0), None));
        assert!(torrent.shows_icon(block(60, 44, 36, 0), None));
        assert!(!torrent.shows_icon(block(60, 45, 36, 0), None));
        assert!(!torrent.shows_icon(None, None));

        let fight = |entity_id, npc_param_id| {
            Some(BossFight {
                entity_id,
                npc_param_id,
            })
        };
        assert!(torrent.shows_icon(None, fight(2045440800, 1)));
        assert!(torrent.shows_icon(block(10, 0, 0, 0), fight(5, 21000010)));
        assert!(!torrent.shows_icon(block(10, 0, 0, 0), fight(5, 6)));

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