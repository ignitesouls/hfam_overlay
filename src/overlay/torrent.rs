//! The Torrent icon: a small half see-through picture just above the game's
//! summoning-monument icon (left edge of the screen), shown where the seed
//! has enabled Torrent.
//!
//! When it shows (`[torrent] show_when`):
//!   "flag" (default)  while event flag 1056458990 is on: the HFaM seeds turn
//!                     it on in areas where the mod enables Torrent but
//!                     vanilla doesn't. Read by game_monitor.rs.
//!   "maps"            the original rule, kept for reference: on the listed
//!                     maps, or during the listed boss fights.
//!
//! Settings live in `[torrent]` in overlay_config.toml (see TorrentConfig in
//! config.rs). Everything except the picture file hot-reloads.
//!
//! Two testing helpers draw text next to the icon (either one also shows the flag):
//!   show_map_name  the map the player is on, e.g. m21_01_00_00
//!   show_boss_ids  the boss fight in progress: entity ID and NPC (NpcParam) ID

use imgui::Ui;

use crate::{
    er::location::{BossFight, map_name},
    overlay::{
        config::{ScreenCorner, TorrentConfig, TorrentTrigger},
        icons::LoadedIcon,
    },
};

/// Top-left point of a box of `size` placed in `corner`, `margin` away from the edges.
pub fn place_in_corner(
    corner: ScreenCorner,
    display: [f32; 2],
    size: [f32; 2],
    margin: [f32; 2],
) -> [f32; 2] {
    let left = margin[0];
    let top = margin[1];
    let right = display[0] - margin[0] - size[0];
    let bottom = display[1] - margin[1] - size[1];
    match corner {
        ScreenCorner::TopLeft => [left, top],
        ScreenCorner::TopRight => [right, top],
        ScreenCorner::BottomLeft => [left, bottom],
        ScreenCorner::BottomRight => [right, bottom],
    }
}

/// The testing lines (map name, boss IDs) that are turned on, top to bottom.
fn debug_lines(
    config: &TorrentConfig,
    flag_on: Option<bool>,
    block_id: Option<i32>,
    boss_fight: Option<BossFight>,
    showing_icon: bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    if (config.show_map_name || config.show_boss_ids) && config.show_when == TorrentTrigger::Flag {
        lines.push(match flag_on {
            Some(true) => format!("flag {}: ON", config.flag),
            Some(false) => format!("flag {}: off", config.flag),
            None => format!("flag {}: (loading)", config.flag),
        });
    }
    if config.show_map_name {
        lines.push(match block_id {
            Some(id) => map_name(id),
            None => "no map (loading)".to_string(),
        });
    }
    if config.show_boss_ids {
        lines.push(match boss_fight {
            Some(fight) => format!(
                "boss: entity {}  npc {}",
                fight.entity_id, fight.npc_param_id
            ),
            None => "no boss fight".to_string(),
        });
    }
    if !lines.is_empty() && showing_icon {
        lines.push("(Torrent icon on)".to_string());
    }
    lines
}

/// Draws the icon (when its conditions are met) and any testing lines. Call
/// once per frame. `flag_on` is the `[torrent] flag` event flag (None while loading).
pub fn draw(
    ui: &Ui,
    icon: Option<&LoadedIcon>,
    config: &TorrentConfig,
    flag_on: Option<bool>,
    block_id: Option<i32>,
    boss_fight: Option<BossFight>,
) {
    let display = ui.io().display_size;
    // Sizes are written for a 1080p screen; scale them to the real one.
    let scale = (display[1] / 1080.0).max(0.1);
    let margin = [config.margin[0] * scale, config.margin[1] * scale];
    let icon_height = config.size * scale;
    let draw_list = ui.get_foreground_draw_list();

    let showing_icon = config.shows_icon(flag_on, block_id, boss_fight);
    if let Some(icon) = icon
        && showing_icon
    {
        let width = icon.width_for_height(icon_height);
        let [x, y] = place_in_corner(config.corner, display, [width, icon_height], margin);
        draw_list
            .add_image(
                icon.texture_for_height(icon_height),
                [x, y],
                [x + width, y + icon_height],
            )
            .col([1.0, 1.0, 1.0, config.opacity])
            .build();
    }

    // Testing lines sit just beyond the icon's spot: above it in the bottom
    // corners, below it in the top corners.
    let lines = debug_lines(config, flag_on, block_id, boss_fight, showing_icon);
    if lines.is_empty() {
        return;
    }
    let line_height = ui.text_line_height_with_spacing();
    let gap = 6.0 * scale;
    let block_height = line_height * lines.len() as f32;
    for (index, line) in lines.iter().enumerate() {
        let size = ui.calc_text_size(line);
        let [x, corner_y] = place_in_corner(config.corner, display, size, margin);
        let y = match config.corner {
            ScreenCorner::TopLeft | ScreenCorner::TopRight => {
                corner_y + icon_height + gap + line_height * index as f32
            }
            ScreenCorner::BottomLeft | ScreenCorner::BottomRight => {
                corner_y - icon_height - gap - block_height + line_height * (index + 1) as f32
            }
        };
        // A dark copy one pixel down-right keeps the text readable on bright scenes.
        draw_list.add_text([x + 1.0, y + 1.0], [0.0, 0.0, 0.0, 0.85], line);
        draw_list.add_text([x, y], [0.93, 0.89, 0.80, 1.0], line);
    }
}