//! The HUD: the always-on scoreboard in the corner of the screen ("two cards"
//! layout, chosen from hud-concepts.png).
//!
//!   ┌──────────────────────────────────────────┐
//!   │ [logo]  HFAM SEED 7                      │
//!   │         ● UNDERWORLD CONNECTED    60 FPS │
//!   │ ┌ YOU ──────────────┐ ┌ TEAM ──────────┐ │
//!   │ │ IGT       1:11:30 │ │ CHECKS      27 │ │
//!   │ │ SHARDS        2/3 │ │ SHARDS    9/18 │ │
//!   │ │ DEATHS          4 │ │ DEATHS       7 │ │
//!   │ └───────────────────┘ └────────────────┘ │
//!   └──────────────────────────────────────────┘
//!
//! Drawn straight onto the screen on a dark see-through panel. The status line
//! under the seed name says whether results are reaching the website. The FPS
//! counter is optional (fps.rs), and the medal you earned sits at the right end
//! of the header (medal.rs). Every text goes through `t()`, for the French
//! overlay (language.rs).
//!
//! Settings: `[hud]` in overlay_config.toml (HudConfig in config.rs).
//! Every size below is in pixels on a 1080p screen; they scale with the screen
//! height and `[hud] scale`.
//!
//! Dear ImGui's safe Rust API can't draw text at a chosen size with a chosen
//! font, so this file calls the underlying C functions (`imgui::sys`) for that.
//! Each `unsafe` block only passes pointers ImGui itself handed out this frame.

use std::{ffi::c_char, ptr};

use imgui::{FontId, Ui, sys};

use crate::overlay::{
    config::HudConfig, icons::LoadedIcon, language::t, medal::Medal, torrent::place_in_corner,
};

/// The HUD's font: Archivo Black, Latin letters only (SIL Open Font License,
/// assets/fonts/OFL-ArchivoBlack.txt).
pub const HUD_FONT: &[u8] = include_bytes!("../../assets/fonts/ArchivoBlack-HUD.ttf");
/// The pixel sizes the HUD font is prepared at: the HUD's text sizes on 1080p,
/// 1440p and 4K screens. Each piece of text is drawn from the closest one, so
/// it's never shrunk or stretched much (which is what made it look pixelated).
pub const HUD_FONT_SIZES: [f32; 14] = [
    11.0, 12.0, 13.0, 15.0, 16.0, 18.0, 21.0, 22.0, 24.0, 28.0, 32.0, 36.0, 42.0, 48.0,
];

// ---- Layout, in 1080p pixels ----
const PANEL_WIDTH: f32 = 470.0;
pub(crate) const PANEL_ROUNDING: f32 = 10.0;
pub(crate) const PAD_LEFT: f32 = 16.0;
pub(crate) const PAD_TOP: f32 = 14.0;
const PAD_RIGHT: f32 = 16.0;
const PAD_BOTTOM: f32 = 16.0;
const LOGO_SIZE: f32 = 58.0;
const LOGO_GAP: f32 = 12.0;
const SEED_SIZE: f32 = 21.0;
const STATUS_SIZE: f32 = 12.0;
/// The medal at the right end of the header, and the space to its left.
const MEDAL_SIZE: f32 = 40.0;
const MEDAL_GAP: f32 = 10.0;
/// The least space between the status and the FPS counter.
const FPS_GAP: f32 = 10.0;
const CARDS_TOP_GAP: f32 = 10.0;
const CARD_GAP: f32 = 10.0;
/// The YOU card is this much wider than the TEAM card (it holds the timer).
const YOU_CARD_SHARE: f32 = 1.15 / 2.15;
const CARD_PAD_X: f32 = 10.0;
const CARD_PAD_Y: f32 = 6.0;
const CARD_ROUNDING: f32 = 7.0;
pub(crate) const CARD_TITLE_SIZE: f32 = 11.0;
pub(crate) const ROW_SIZE: f32 = 18.0;
const ROW_HEIGHT: f32 = 21.0;

// ---- Fixed colours (the configurable ones are in HudConfig) ----
pub(crate) const MUTED: [f32; 3] = [0.553, 0.533, 0.482]; // #8d887b
pub(crate) const GOLD_LINE: [f32; 3] = [0.788, 0.655, 0.361]; // #c9a75c
/// The dark panel behind the HUD (and the checks menu).
pub(crate) const PANEL_FILL: [f32; 3] = [0.067, 0.075, 0.059]; // #11130f
/// How strong the panel's gold border is.
pub(crate) const PANEL_BORDER_ALPHA: f32 = 0.55;
const GREEN: [f32; 3] = [0.624, 0.816, 0.541]; // #9fd08a
const RED: [f32; 3] = [1.0, 0.541, 0.451]; // #ff8a73
const AMBER: [f32; 3] = [0.910, 0.710, 0.290]; // #e8b54a

/// The status line under the seed name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudStatus {
    /// The website answered the last upload.
    Connected,
    /// Waiting for the first answer from the website.
    Connecting,
    /// The last upload failed.
    NotConnected,
    /// Connected, but the loaded character isn't from this run.
    WrongCharacter,
    /// No competition_config.toml: a practice/training seed, played offline.
    Offline,
    /// competition_config.toml is there but can't be used (details in the console).
    OverlayFileProblem,
    /// overlay_config.toml has an error (details in the console).
    SettingsError,
}

impl HudStatus {
    fn text_and_color(self) -> (&'static str, [f32; 3]) {
        match self {
            Self::Connected => ("UNDERWORLD CONNECTED", GREEN),
            Self::Connecting => ("CONNECTING...", MUTED),
            Self::NotConnected => ("NOT CONNECTED \u{b7} NOT UPLOADING", RED),
            Self::WrongCharacter => ("WRONG CHARACTER \u{b7} NOT UPLOADING", AMBER),
            Self::Offline => ("OFFLINE MODE", MUTED),
            Self::OverlayFileProblem => ("OVERLAY FILE PROBLEM \u{b7} SEE CONSOLE", AMBER),
            Self::SettingsError => ("SETTINGS ERROR \u{b7} PRESS = FOR DETAILS", RED),
        }
    }
}

/// What the HUD shows this frame (built in ui.rs from the game and the website).
pub struct HudValues {
    pub seed_name: String,
    pub status: HudStatus,
    pub your_igt: String,
    /// True once you've finished: Your IGT is frozen and drawn in the finished colour.
    pub finished: bool,
    /// "2/3": your shards / the shards one player needs for Enir-Ilim.
    pub your_shards: String,
    pub your_deaths: String,
    /// "9/18": shards the team has found / shards the seed requires.
    pub team_shards: String,
    pub team_checks: String,
    /// Both players' deaths added together.
    pub team_deaths: String,
    /// Offline mode: the right-hand card shows this seed's checks (done and
    /// left, from the overlay's own check list) instead of the team.
    pub offline: bool,
    /// A solo practice run: the team card is titled SOLO instead of TEAM.
    pub solo: bool,
    pub checks_done: String,
    pub checks_left: String,
    /// A short message that replaces the status line for a few seconds,
    /// e.g. "QUIT-OUT +0.5S".
    pub notice: Option<String>,
    /// Added after the status line while something is on, e.g. "2X SPEED".
    pub status_tag: Option<String>,
    /// The FPS counter's number. None = turned off.
    pub fps: Option<u32>,
}

/// Always H:MM:SS, like a race timer: "0:04:09", "1:11:30", "10:00:00".
pub fn format_igt(milliseconds: u64) -> String {
    let total_seconds = milliseconds / 1_000;
    let (hours, remainder) = (total_seconds / 3_600, total_seconds % 3_600);
    format!("{hours}:{:02}:{:02}", remainder / 60, remainder % 60)
}

/// The shards each player needs in their own game to enter Enir-Ilim.
pub const SHARDS_PER_PLAYER: u32 = 3;

/// "5/8" when the seed has a shard requirement, otherwise just "5".
pub fn format_shards(found: u32, required: Option<u32>) -> String {
    match required {
        Some(required) => format!("{found}/{required}"),
        None => found.to_string(),
    }
}

/// 1080p pixels -> real pixels for the HUD: the screen height, times `[hud] scale`.
pub fn hud_scale(display: [f32; 2], config: &HudConfig) -> f32 {
    (display[1] / 1080.0).max(0.1) * config.scale
}

/// Height of one YOU / TEAM card, in real pixels.
fn card_height(s: f32) -> f32 {
    CARD_PAD_Y * s * 2.0 + CARD_TITLE_SIZE * s * 1.3 + ROW_HEIGHT * s * 3.0
}

/// Where the HUD panel is this frame: (top-left, bottom-right) in real pixels.
/// The checks menu uses this to sit right under (or over) it.
pub fn panel_rect(display: [f32; 2], config: &HudConfig) -> ([f32; 2], [f32; 2]) {
    let s = hud_scale(display, config);
    let width = PANEL_WIDTH * s;
    let height = (PAD_TOP + LOGO_SIZE + CARDS_TOP_GAP + PAD_BOTTOM) * s + card_height(s);
    let margin = [config.margin[0] * s, config.margin[1] * s];
    let [left, top] = place_in_corner(config.corner, display, [width, height], margin);
    ([left, top], [left + width, top + height])
}

/// A panel's drawn rectangle: where it touches a screen edge, that side is
/// pushed `bleed` pixels off-screen so its border and rounded corner don't show.
pub(crate) fn bleed_off_edges(
    min: [f32; 2],
    max: [f32; 2],
    display: [f32; 2],
    bleed: f32,
) -> ([f32; 2], [f32; 2]) {
    (
        [
            if min[0] <= 0.5 {
                min[0] - bleed
            } else {
                min[0]
            },
            if min[1] <= 0.5 {
                min[1] - bleed
            } else {
                min[1]
            },
        ],
        [
            if max[0] >= display[0] - 0.5 {
                max[0] + bleed
            } else {
                max[0]
            },
            if max[1] >= display[1] - 0.5 {
                max[1] + bleed
            } else {
                max[1]
            },
        ],
    )
}

/// Packs a colour the way ImGui stores it (0xAABBGGRR).
pub(crate) fn pack(color: [f32; 3], alpha: f32) -> u32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    (channel(alpha) << 24)
        | (channel(color[2]) << 16)
        | (channel(color[1]) << 8)
        | channel(color[0])
}

fn vec2(x: f32, y: f32) -> sys::ImVec2 {
    sys::ImVec2 { x, y }
}

/// Gets ImGui's pointer to each prepared HUD font, for a Painter. The fonts
/// live in the font atlas for as long as the overlay runs; each is pushed just
/// long enough to read its pointer.
pub(crate) fn font_pointers(ui: &Ui, fonts: &[(f32, FontId)]) -> Vec<(f32, *mut sys::ImFont)> {
    fonts
        .iter()
        .map(|&(size, id)| {
            let _font = ui.push_font(id);
            (size, unsafe { sys::igGetFont() })
        })
        .collect()
}

/// Draws with the HUD font at any size: onto the foreground (the HUD itself)
/// or into a window (the checks menu's headings).
pub(crate) struct Painter {
    draw_list: *mut sys::ImDrawList,
    /// The HUD font at each prepared size: (size, ImGui's pointer to it).
    fonts: Vec<(f32, *mut sys::ImFont)>,
    /// 1080p pixels -> real pixels.
    scale: f32,
}

impl Painter {
    /// A painter for `draw_list` (from igGetForegroundDrawList or igGetWindowDrawList).
    pub(crate) fn new(
        draw_list: *mut sys::ImDrawList,
        fonts: Vec<(f32, *mut sys::ImFont)>,
        scale: f32,
    ) -> Self {
        Self {
            draw_list,
            fonts,
            scale,
        }
    }

    /// The prepared font closest to `size`, preferring one slightly bigger
    /// (shrinking a little looks better than stretching).
    fn font(&self, size: f32) -> *mut sys::ImFont {
        let cost = |prepared: f32| {
            if prepared >= size {
                prepared - size
            } else {
                (size - prepared) * 2.0
            }
        };
        self.fonts
            .iter()
            .min_by(|a, b| cost(a.0).total_cmp(&cost(b.0)))
            .map_or(ptr::null_mut(), |&(_, font)| font)
    }

    pub(crate) fn measure(&self, size: f32, text: &str) -> f32 {
        let mut out = vec2(0.0, 0.0);
        let range = text.as_bytes().as_ptr_range();
        unsafe {
            sys::ImFont_CalcTextSizeA(
                &mut out,
                self.font(size),
                size,
                f32::MAX,
                0.0,
                range.start.cast::<c_char>(),
                range.end.cast::<c_char>(),
                ptr::null_mut(),
            );
        }
        out.x
    }

    fn raw_text(&self, size: f32, pos: [f32; 2], color: u32, text: &str) {
        let range = text.as_bytes().as_ptr_range();
        unsafe {
            sys::ImDrawList_AddText_FontPtr(
                self.draw_list,
                self.font(size),
                size,
                // Whole pixels: text placed between pixels looks blurry.
                vec2(pos[0].round(), pos[1].round()),
                color,
                range.start.cast::<c_char>(),
                range.end.cast::<c_char>(),
                0.0,
                ptr::null(),
            );
        }
    }

    /// Text with a soft one-pixel shadow underneath, for crisp edges on the panel.
    pub(crate) fn text(&self, size: f32, pos: [f32; 2], color: [f32; 3], text: &str) {
        let shadow = self.scale.max(1.0);
        self.raw_text(
            size,
            [pos[0], pos[1] + shadow],
            pack([0.0, 0.0, 0.0], 0.6),
            text,
        );
        self.raw_text(size, pos, pack(color, 1.0), text);
    }

    /// Text whose right edge is at `right`.
    pub(crate) fn text_right(&self, size: f32, right: f32, y: f32, color: [f32; 3], text: &str) {
        self.text(size, [right - self.measure(size, text), y], color, text);
    }

    /// Small letter-spaced caps, for the card titles ("YOU", "TEAM").
    pub(crate) fn spaced(&self, size: f32, pos: [f32; 2], color: [f32; 3], text: &str) {
        let spacing = size * 0.14;
        let mut x = pos[0];
        for (start, letter) in text.char_indices() {
            let piece = &text[start..start + letter.len_utf8()];
            self.text(size, [x, pos[1]], color, piece);
            x += self.measure(size, piece) + spacing;
        }
    }

    /// `text`, shortened with "..." if it's wider than `max_width`.
    pub(crate) fn fit(&self, size: f32, text: &str, max_width: f32) -> String {
        if self.measure(size, text) <= max_width {
            return text.to_string();
        }
        let mut shortened = text.to_string();
        while !shortened.is_empty() {
            shortened.pop();
            let candidate = format!("{}...", shortened.trim_end());
            if self.measure(size, &candidate) <= max_width {
                return candidate;
            }
        }
        String::new()
    }

    pub(crate) fn rect(
        &self,
        min: [f32; 2],
        max: [f32; 2],
        fill: u32,
        border: u32,
        rounding: f32,
        thickness: f32,
    ) {
        let all = sys::ImDrawFlags_RoundCornersAll as sys::ImDrawFlags;
        unsafe {
            sys::ImDrawList_AddRectFilled(
                self.draw_list,
                vec2(min[0], min[1]),
                vec2(max[0], max[1]),
                fill,
                rounding,
                all,
            );
            sys::ImDrawList_AddRect(
                self.draw_list,
                vec2(min[0], min[1]),
                vec2(max[0], max[1]),
                border,
                rounding,
                all,
                thickness,
            );
        }
    }

    /// A plain filled rectangle (no border), e.g. a thin divider line.
    pub(crate) fn fill(&self, min: [f32; 2], max: [f32; 2], color: u32) {
        unsafe {
            sys::ImDrawList_AddRectFilled(
                self.draw_list,
                vec2(min[0], min[1]),
                vec2(max[0], max[1]),
                color,
                0.0,
                0,
            );
        }
    }

    /// A picture `height` pixels tall, multiplied by `tint` (white = unchanged).
    pub(crate) fn image(&self, icon: &LoadedIcon, pos: [f32; 2], height: f32, tint: [f32; 3]) {
        unsafe {
            sys::ImDrawList_AddImage(
                self.draw_list,
                icon.texture_for_height(height).id() as sys::ImTextureID,
                vec2(pos[0], pos[1]),
                vec2(pos[0] + icon.width_for_height(height), pos[1] + height),
                vec2(0.0, 0.0),
                vec2(1.0, 1.0),
                pack(tint, 1.0),
            );
        }
    }

    fn dot(&self, center: [f32; 2], radius: f32, color: [f32; 3]) {
        unsafe {
            // A faint halo, then the dot.
            sys::ImDrawList_AddCircleFilled(
                self.draw_list,
                vec2(center[0], center[1]),
                radius * 1.9,
                pack(color, 0.25),
                16,
            );
            sys::ImDrawList_AddCircleFilled(
                self.draw_list,
                vec2(center[0], center[1]),
                radius,
                pack(color, 1.0),
                16,
            );
        }
    }

    /// One "LABEL ...... value" line inside a card.
    fn row(
        &self,
        left: f32,
        right: f32,
        y: f32,
        label: &str,
        value: &str,
        label_color: [f32; 3],
        value_color: [f32; 3],
    ) {
        let size = ROW_SIZE * self.scale;
        self.text(size, [left, y], label_color, label);
        self.text_right(size, right, y, value_color, value);
    }
}

/// Draws the whole HUD. Call once per frame, after the overlay's windows.
/// `medal`: the one you earned on this seed, and its picture.
pub fn draw(
    ui: &Ui,
    fonts: &[(f32, FontId)],
    logo: Option<&LoadedIcon>,
    medal: Option<(Medal, &LoadedIcon)>,
    config: &HudConfig,
    values: &HudValues,
) {
    let fonts = font_pointers(ui, fonts);
    if fonts.is_empty() {
        return;
    }
    let display = ui.io().display_size;
    let s = hud_scale(display, config);
    let p = Painter::new(unsafe { sys::igGetForegroundDrawList() }, fonts, s);

    // ---- Panel size and place ----
    let row_height = ROW_HEIGHT * s;
    let card_height = card_height(s);
    let ([left, top], [right, bottom]) = panel_rect(display, config);

    // Where the panel touches a screen edge, push that side off-screen so its
    // border and rounded corner don't show there.
    let (panel_min, panel_max) = bleed_off_edges(
        [left, top],
        [right, bottom],
        display,
        PANEL_ROUNDING * s + 4.0,
    );
    p.rect(
        panel_min,
        panel_max,
        pack(PANEL_FILL, config.panel_opacity),
        pack(GOLD_LINE, PANEL_BORDER_ALPHA),
        PANEL_ROUNDING * s,
        2.0 * s,
    );

    // ---- Header: logo, seed name, status ----
    let content_left = left + PAD_LEFT * s;
    let content_right = right - PAD_RIGHT * s;
    let header_top = top + PAD_TOP * s;
    let logo_size = LOGO_SIZE * s;
    let mut text_left = content_left;
    if let Some(icon) = logo {
        let logo_width = icon.width_for_height(logo_size).min(logo_size * 1.6);
        unsafe {
            sys::ImDrawList_AddImage(
                p.draw_list,
                icon.texture_for_height(logo_size).id() as sys::ImTextureID,
                vec2(content_left, header_top),
                vec2(content_left + logo_width, header_top + logo_size),
                vec2(0.0, 0.0),
                vec2(1.0, 1.0),
                pack([1.0, 1.0, 1.0], 1.0),
            );
        }
        text_left += logo_width + LOGO_GAP * s;
    }

    // The medal takes the right end of both lines.
    let mut text_right = content_right;
    if let Some((medal, icon)) = medal {
        let size = MEDAL_SIZE * s;
        let width = icon.width_for_height(size);
        p.image(
            icon,
            [content_right - width, header_top + (logo_size - size) / 2.0],
            size,
            medal.color(),
        );
        text_right -= width + MEDAL_GAP * s;
    }

    let (seed_size, status_size) = (SEED_SIZE * s, STATUS_SIZE * s);
    let header_text_height = seed_size + 5.0 * s + status_size;
    let seed_y = header_top + (logo_size - header_text_height) / 2.0;
    let seed_name = p.fit(
        seed_size,
        &values.seed_name.to_uppercase(),
        text_right - text_left,
    );
    p.text(
        seed_size,
        [text_left, seed_y],
        config.value_color,
        &seed_name,
    );

    let status_y = seed_y + seed_size + 5.0 * s;
    let (status_text, status_color) = match &values.notice {
        Some(notice) => (notice.as_str(), AMBER),
        None => {
            let (text, color) = values.status.text_and_color();
            (t(text), color)
        }
    };
    let dot_radius = 4.5 * s;
    p.dot(
        [text_left + dot_radius, status_y + status_size * 0.55],
        dot_radius,
        status_color,
    );
    let status_left = text_left + dot_radius * 2.0 + 6.0 * s;
    let status_text = p.fit(status_size, status_text, text_right - status_left);
    p.text(
        status_size,
        [status_left, status_y],
        status_color,
        &status_text,
    );
    let mut status_right = status_left + p.measure(status_size, &status_text);
    // "· 2X SPEED" after the status, in amber, while it's on.
    if let Some(tag) = &values.status_tag {
        let room = text_right - status_right;
        let tag = p.fit(status_size, &format!(" \u{b7} {tag}"), room);
        p.text(status_size, [status_right, status_y], AMBER, &tag);
        status_right += p.measure(status_size, &tag);
    }
    // The FPS counter at the end of the line. A long status (something's wrong)
    // matters more, so the counter waits if there's no room for both.
    if let Some(fps) = values.fps {
        let fps = format!("{fps} FPS");
        if status_right + FPS_GAP * s + p.measure(status_size, &fps) <= text_right {
            p.text_right(status_size, text_right, status_y, MUTED, &fps);
        }
    }

    // ---- The two cards ----
    let cards_top = header_top + logo_size + CARDS_TOP_GAP * s;
    let inner_width = content_right - content_left;
    let you_width = (inner_width - CARD_GAP * s) * YOU_CARD_SHARE;
    let you = [content_left, content_left + you_width];
    let team = [content_left + you_width + CARD_GAP * s, content_right];

    let igt_color = if values.finished {
        config.finished_color
    } else {
        config.value_color
    };
    let cards: [(&str, [f32; 2], Vec<(&str, &str, [f32; 3])>); 2] = [
        (
            "YOU",
            you,
            vec![
                ("IGT", values.your_igt.as_str(), igt_color),
                ("SHARDS", values.your_shards.as_str(), config.value_color),
                ("DEATHS", values.your_deaths.as_str(), config.value_color),
            ],
        ),
        if values.offline {
            (
                "CHECKS",
                team,
                vec![
                    ("DONE", values.checks_done.as_str(), config.value_color),
                    ("LEFT", values.checks_left.as_str(), config.value_color),
                ],
            )
        } else {
            (
                if values.solo { "SOLO" } else { "TEAM" },
                team,
                vec![
                    ("CHECKS", values.team_checks.as_str(), config.value_color),
                    ("SHARDS", values.team_shards.as_str(), config.value_color),
                    ("DEATHS", values.team_deaths.as_str(), config.value_color),
                ],
            )
        },
    ];
    for (title, [card_left, card_right], rows) in cards {
        p.rect(
            [card_left, cards_top],
            [card_right, cards_top + card_height],
            pack([0.0, 0.0, 0.0], 0.25),
            pack(GOLD_LINE, 0.4),
            CARD_ROUNDING * s,
            1.0 * s.max(1.0),
        );
        let inner_left = card_left + CARD_PAD_X * s;
        let inner_right = card_right - CARD_PAD_X * s;
        let title_top = cards_top + CARD_PAD_Y * s;
        p.spaced(CARD_TITLE_SIZE * s, [inner_left, title_top], MUTED, t(title));
        let mut row_top = title_top + CARD_TITLE_SIZE * s * 1.3;
        for (label, value, value_color) in rows {
            let y = row_top + (row_height - ROW_SIZE * s) / 2.0;
            p.row(
                inner_left,
                inner_right,
                y,
                t(label),
                value,
                config.label_color,
                value_color,
            );
            row_top += row_height;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{bleed_off_edges, format_igt, format_shards, pack, panel_rect};
    use crate::overlay::config::{HudConfig, ScreenCorner};

    #[test]
    fn formats_igt_like_a_race_timer() {
        assert_eq!(format_igt(0), "0:00:00");
        assert_eq!(format_igt(4_290_999), "1:11:30");
        assert_eq!(format_igt(36_000_000), "10:00:00");
    }

    #[test]
    fn formats_team_shards_with_the_requirement() {
        assert_eq!(format_shards(5, Some(8)), "5/8");
        assert_eq!(format_shards(5, None), "5");
    }

    #[test]
    fn panel_sits_in_its_corner() {
        let config = HudConfig {
            corner: ScreenCorner::TopRight,
            margin: [0.0, 0.0],
            ..HudConfig::default()
        };
        let ([left, top], [right, bottom]) = panel_rect([1920.0, 1080.0], &config);
        assert_eq!((top, right), (0.0, 1920.0));
        assert!(left > 1000.0 && bottom > 100.0 && bottom < 400.0);
    }

    #[test]
    fn only_sides_touching_the_screen_edge_bleed_off() {
        let (min, max) = bleed_off_edges([1450.0, 0.0], [1920.0, 230.0], [1920.0, 1080.0], 14.0);
        assert_eq!(min, [1450.0, -14.0]);
        assert_eq!(max, [1934.0, 230.0]);
    }

    #[test]
    fn packs_colours_the_way_imgui_expects() {
        assert_eq!(pack([1.0, 0.0, 0.0], 1.0), 0xFF00_00FF);
        assert_eq!(pack([0.0, 0.0, 1.0], 0.0), 0x00FF_0000);
    }
}