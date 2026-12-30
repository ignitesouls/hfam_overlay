//! The checks menu: opens right under the HUD (or right above it when the HUD
//! is in a bottom corner), the same width, as tall as it needs up to the edge
//! of the screen. It never covers the HUD.
//!
//! Two views, switched with `[input] toggle_summary`:
//!
//!   CHECKS   every check from the `[boss] data_file` list, by region, with
//!            the ones you've done ticked and greyed out.
//!   SUMMARY  checks left per region (and which ones), checks done (coloured
//!            by who did them: you, your teammate or both), where you found
//!            your shards, and where you found O Mother (worked out in found.rs).
//!
//! Your teammate's checks come from the website (competition.rs), so they
//! only show while connected, and not on a solo run.
//!
//! The panel behind it is drawn like the HUD's (same dark fill, gold border,
//! rounded corners, and the same "runs off-screen at the screen edge"), and
//! the headings use the HUD font. Check and region names use the main font,
//! so other languages' data files still show.
//!
//! Texts and names go through `t()`, for the French overlay (language.rs).

use std::collections::{HashMap, HashSet};

use imgui::{Condition, FontId, StyleColor, StyleVar, TreeNodeFlags, Ui, WindowFlags, sys};

use crate::overlay::{
    config::{HudConfig, ScreenCorner},
    data::RegionData,
    found::FoundAt,
    hud::{
        CARD_TITLE_SIZE, GOLD_LINE, MUTED, PAD_LEFT, PAD_TOP, PANEL_BORDER_ALPHA, PANEL_FILL,
        PANEL_ROUNDING, Painter, bleed_off_edges, font_pointers, hud_scale, pack, panel_rect,
    },
    language::{t, t_with},
};

// ---- Sizes, in 1080p pixels (scaled like the HUD) ----
/// Space between the HUD and the menu.
const GAP: f32 = 8.0;
/// The menu stops this far from the far edge of the screen.
const EDGE_MARGIN: f32 = 12.0;
/// The menu is never shorter than this (it grows to fit its content).
const MIN_HEIGHT: f32 = 60.0;
/// "CHECKS" / "SUMMARY" at the top.
const TITLE_SIZE: f32 = 15.0;
/// ImGui's usual indent for a tree node's children, in 1080p pixels.
const INDENT: f32 = 21.0;

// ---- Who did a check (Summary and Checks views) ----
/// Done by you: gold.
const YOU_COLOR: [f32; 3] = [0.88, 0.76, 0.49];
/// Done by your teammate (not you): blue.
const TEAMMATE_COLOR: [f32; 3] = [0.55, 0.73, 1.0];
/// Done by both of you: green.
const BOTH_COLOR: [f32; 3] = [0.62, 0.85, 0.52];

/// Who on the team has done a check. Pure, so it's tested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoneBy {
    Nobody,
    You,
    Teammate,
    Both,
}

impl DoneBy {
    pub fn of(you: bool, teammate: bool) -> Self {
        match (you, teammate) {
            (false, false) => Self::Nobody,
            (true, false) => Self::You,
            (false, true) => Self::Teammate,
            (true, true) => Self::Both,
        }
    }

    /// The colour a done check is drawn in (None = not done).
    pub fn color(self) -> Option<[f32; 3]> {
        match self {
            Self::Nobody => None,
            Self::You => Some(YOU_COLOR),
            Self::Teammate => Some(TEAMMATE_COLOR),
            Self::Both => Some(BOTH_COLOR),
        }
    }
}

/// The pixel sizes the list font is prepared at (ui.rs adds them): `[common]
/// font_size` scaled to the screen, from 720p up to 4K with `[hud] scale`.
/// Drawing from the closest one keeps the text sharp at any resolution.
pub const MENU_FONT_SIZES: [f32; 16] = [
    12.0, 13.0, 14.0, 15.0, 16.0, 18.0, 20.0, 22.0, 24.0, 27.0, 30.0, 33.0, 36.0, 40.0, 44.0, 48.0,
];

/// Which view the menu shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuView {
    #[default]
    Checks,
    Summary,
}

/// Everything the menu shows this frame (gathered in ui.rs).
pub struct MenuData<'a> {
    pub regions: &'a [RegionData],
    /// Each check's flag: true = done.
    pub flags: &'a HashMap<i32, bool>,
    /// Shards in your inventory.
    pub shards_held: u32,
    /// Where your shards were found: the done shard checks (exact, from the
    /// seed's regulation) or the found-list's (found.rs) best guesses.
    pub found_shards: &'a [FoundAt],
    /// True when `found_shards` comes from the regulation (exact).
    pub shards_exact: bool,
    /// Where O Mother was found (None = not yet).
    pub o_mother_found: Option<FoundAt>,
    /// False when `[summary]` has no O Mother setting.
    pub o_mother_set_up: bool,
    /// The list font at each prepared size (MENU_FONT_SIZES).
    pub list_fonts: &'a [(f32, FontId)],
    /// `[common] font_size`: the list text's size on a 1080p screen.
    pub list_font_size: f32,
    /// The keys from `[input]`, for the hint at the bottom.
    pub close_key: Option<&'a str>,
    pub summary_key: Option<&'a str>,
    /// overlay_config.toml's error, shown at the top in red.
    pub config_error: Option<&'a str>,
    /// Your teammate's done checks, from the website. None = offline, solo,
    /// or not connected yet: the menu then shows only your own checks.
    pub teammate_checks: Option<&'a [i32]>,
}

/// The prepared size closest to `wanted`, preferring one slightly bigger
/// (shrinking a little looks better than stretching). Pure, so it's tested.
pub fn closest_size(sizes: &[f32], wanted: f32) -> Option<usize> {
    let cost = |prepared: f32| {
        if prepared >= wanted {
            prepared - wanted
        } else {
            (wanted - prepared) * 2.0
        }
    };
    (0..sizes.len()).min_by(|&a, &b| cost(sizes[a]).total_cmp(&cost(sizes[b])))
}

/// Where the menu goes, as (top-left, size), given the HUD's rectangle.
/// Pure maths, so it's tested below.
pub fn menu_rect(
    hud_min: [f32; 2],
    hud_max: [f32; 2],
    display: [f32; 2],
    hud_at_top: bool,
    scale: f32,
    wanted_height: f32,
) -> ([f32; 2], [f32; 2]) {
    let gap = GAP * scale;
    let edge = EDGE_MARGIN * scale;
    let width = hud_max[0] - hud_min[0];
    // Room between the HUD and the far edge of the screen.
    let room = if hud_at_top {
        display[1] - edge - (hud_max[1] + gap)
    } else {
        hud_min[1] - gap - edge
    }
    .max(1.0);
    let height = wanted_height.max(MIN_HEIGHT * scale).min(room).max(1.0);
    let top = if hud_at_top {
        hud_max[1] + gap
    } else {
        hud_min[1] - gap - height
    };
    ([hud_min[0], top], [width, height])
}

/// One check, found by its flag ID: (check, place, region name).
type CheckInfo = (String, String, String);

pub struct ChecksMenu {
    pub view: MenuView,
    /// How tall the content was last frame, so the window fits it.
    content_height: f32,
    /// Flag ID -> check, for naming where things were found.
    by_flag: HashMap<i32, CheckInfo>,
}

impl ChecksMenu {
    pub fn new(regions: &[RegionData]) -> Self {
        let by_flag = regions
            .iter()
            .flat_map(|region| {
                region.bosses.iter().map(|check| {
                    (
                        check.flag_id,
                        (
                            check.boss.clone(),
                            check.place.clone(),
                            region.region_name.clone(),
                        ),
                    )
                })
            })
            .collect();
        Self {
            view: MenuView::Checks,
            content_height: 0.0,
            by_flag,
        }
    }

    /// Draws the menu. Call once per frame while it's open.
    pub fn draw(&mut self, ui: &Ui, fonts: &[(f32, FontId)], hud: &HudConfig, data: &MenuData) {
        let display = ui.io().display_size;
        let s = hud_scale(display, hud);
        let (hud_min, hud_max) = panel_rect(display, hud);
        let at_top = matches!(hud.corner, ScreenCorner::TopLeft | ScreenCorner::TopRight);
        let (pos, size) = menu_rect(hud_min, hud_max, display, at_top, s, self.content_height);

        // ---- The panel, like the HUD's, behind the window ----
        let fonts = font_pointers(ui, fonts);
        let background = Painter::new(unsafe { sys::igGetBackgroundDrawList() }, fonts.clone(), s);
        let (panel_min, panel_max) = bleed_off_edges(
            pos,
            [pos[0] + size[0], pos[1] + size[1]],
            display,
            PANEL_ROUNDING * s + 4.0,
        );
        background.rect(
            panel_min,
            panel_max,
            pack(PANEL_FILL, hud.panel_opacity),
            pack(GOLD_LINE, PANEL_BORDER_ALPHA),
            PANEL_ROUNDING * s,
            2.0 * s,
        );

        // ---- The window: see-through, no border (the panel is the look) ----
        let _border = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
        let _padding = ui.push_style_var(StyleVar::WindowPadding([PAD_LEFT * s, PAD_TOP * s]));
        let _text = ui.push_style_color(StyleColor::Text, with_alpha(hud.value_color, 1.0));
        // Tick boxes like the HUD's cards (dark, thin gold edge), and a tighter
        // list than ImGui's default.
        let _box = ui.push_style_color(StyleColor::FrameBg, [0.0, 0.0, 0.0, 0.35]);
        let _box_hover = ui.push_style_color(StyleColor::FrameBgHovered, [0.0, 0.0, 0.0, 0.5]);
        let _box_press = ui.push_style_color(StyleColor::FrameBgActive, [0.0, 0.0, 0.0, 0.6]);
        let _box_edge = ui.push_style_color(StyleColor::Border, with_alpha(GOLD_LINE, 0.4));
        let _frame_padding = ui.push_style_var(StyleVar::FramePadding([3.0 * s, 1.0 * s]));
        let _item_spacing = ui.push_style_var(StyleVar::ItemSpacing([8.0 * s, 3.0 * s]));
        let _indent = ui.push_style_var(StyleVar::IndentSpacing(INDENT * s));
        // The list text, sized for this screen.
        let sizes = data
            .list_fonts
            .iter()
            .map(|&(size, _)| size)
            .collect::<Vec<_>>();
        let list_font = closest_size(&sizes, data.list_font_size * s).map(|i| data.list_fonts[i].1);
        let flags = WindowFlags::NO_TITLE_BAR
            | WindowFlags::NO_RESIZE
            | WindowFlags::NO_MOVE
            | WindowFlags::NO_COLLAPSE
            | WindowFlags::NO_SAVED_SETTINGS
            | WindowFlags::NO_BACKGROUND
            | WindowFlags::NO_FOCUS_ON_APPEARING
            | WindowFlags::NO_NAV;
        let measured = ui
            .window("hfam_checks_menu")
            .position(pos, Condition::Always)
            .size(size, Condition::Always)
            .flags(flags)
            .build(|| {
                let _list_font = list_font.map(|id| ui.push_font(id));
                // Headings go in the window, so they scroll and clip with it.
                let painter = Painter::new(unsafe { sys::igGetWindowDrawList() }, fonts, s);
                if let Some(error) = data.config_error {
                    let _red = ui.push_style_color(StyleColor::Text, [1.0, 0.45, 0.4, 1.0]);
                    ui.text_wrapped(t_with("overlay_config.toml has an error: {0}", error));
                    ui.spacing();
                }
                match self.view {
                    MenuView::Checks => self.checks_view(ui, &painter, s, hud, data),
                    MenuView::Summary => self.summary_view(ui, &painter, s, hud, data),
                }
                key_hint(ui, &painter, s, self.view, data);
                // Content height (window coordinates already count the scroll),
                // plus the bottom padding, for next frame's window size.
                let spacing = unsafe { (*sys::igGetStyle()).ItemSpacing.y };
                ui.cursor_pos()[1] - spacing + PAD_TOP * s
            });
        if let Some(height) = measured {
            self.content_height = height;
        }
    }

    /// The full list: every region (open while it has checks left), every check.
    fn checks_view(&self, ui: &Ui, p: &Painter, s: f32, hud: &HudConfig, data: &MenuData) {
        let (done, total) = count(data.regions, data.flags);
        title(
            ui,
            p,
            s,
            "CHECKS",
            hud.label_color,
            &format!("{done} / {total}"),
            hud.value_color,
        );

        if data.regions.is_empty() {
            ui.text_disabled(t("No checks list loaded: see [boss] data_file."));
            return;
        }
        let teammate: HashSet<i32> = data.teammate_checks.unwrap_or(&[]).iter().copied().collect();
        for (index, region) in data.regions.iter().enumerate() {
            let region_done = region
                .bosses
                .iter()
                .filter(|check| is_done(data.flags, check.flag_id))
                .count();
            let region_total = region.bosses.len();
            let finished = region_done == region_total;

            // "###" keeps the node's ID the same while its count changes.
            let node = {
                let _muted =
                    finished.then(|| ui.push_style_color(StyleColor::Text, with_alpha(MUTED, 1.0)));
                ui.tree_node_config(format!("{}###region{index}", t(&region.region_name)))
                    .flags(TreeNodeFlags::SPAN_AVAIL_WIDTH)
                    .opened(!finished, Condition::Once)
                    .push()
            };
            right_aligned(
                ui,
                &format!("{region_done}/{region_total}"),
                if finished { MUTED } else { hud.label_color },
            );
            if let Some(_node) = node {
                for check in &region.bosses {
                    let mut ticked = is_done(data.flags, check.flag_id);
                    {
                        // Done by you: greyed out. Done only by your teammate: blue.
                        let color = if ticked {
                            Some(MUTED)
                        } else if teammate.contains(&check.flag_id) {
                            Some(TEAMMATE_COLOR)
                        } else {
                            None
                        };
                        let _color = color
                            .map(|color| ui.push_style_color(StyleColor::Text, with_alpha(color, 1.0)));
                        // Clicking it changes nothing: the game decides what's done.
                        ui.checkbox(
                            format!("{}###check{}", t(&check.boss), check.flag_id),
                            &mut ticked,
                        );
                    }
                    if !check.place.is_empty() {
                        ui.same_line();
                        ui.text_disabled(t(&check.place));
                    }
                }
            }
        }
    }

    /// The condensed view: checks left, checks done (by whom), shards, O Mother.
    fn summary_view(&self, ui: &Ui, p: &Painter, s: f32, hud: &HudConfig, data: &MenuData) {
        let team_mode = data.teammate_checks.is_some();
        let teammate: HashSet<i32> = data.teammate_checks.unwrap_or(&[]).iter().copied().collect();
        let done_by =
            |flag: i32| DoneBy::of(is_done(data.flags, flag), teammate.contains(&flag));

        // "Left" = nobody on the team has done it yet.
        let checks = || data.regions.iter().flat_map(|region| region.bosses.iter());
        let total = checks().count();
        let left = checks()
            .filter(|check| done_by(check.flag_id) == DoneBy::Nobody)
            .count();
        let headline = if total > 0 && left == 0 {
            t("ALL DONE").to_string()
        } else {
            t_with("{0} LEFT", left)
        };
        title(
            ui,
            p,
            s,
            "SUMMARY",
            hud.label_color,
            &headline,
            hud.value_color,
        );

        // ---- Checks left, per region, with their names ----
        section(
            ui,
            p,
            s,
            if team_mode { "CHECKS LEFT FOR THE TEAM" } else { "CHECKS LEFT" },
            None,
        );
        let mut any_left = false;
        for region in data.regions {
            let remaining = region
                .bosses
                .iter()
                .filter(|check| done_by(check.flag_id) == DoneBy::Nobody)
                .map(|check| t(&check.boss))
                .collect::<Vec<_>>();
            if remaining.is_empty() {
                continue;
            }
            any_left = true;
            ui.text(t(&region.region_name));
            right_aligned(ui, &remaining.len().to_string(), hud.label_color);
            ui.indent();
            ui.text_disabled_wrapped(remaining.join("  \u{b7}  "));
            ui.unindent();
        }
        if !any_left {
            ui.text_disabled(t(if total == 0 {
                "No checks list loaded."
            } else {
                "Every check is done."
            }));
        }

        // ---- Checks done, per region, coloured by who did them ----
        ui.dummy([0.0, 6.0 * s]);
        let done_total = total - left;
        section(
            ui,
            p,
            s,
            "CHECKS DONE",
            Some((&done_total.to_string(), hud.label_color)),
        );
        if team_mode {
            colored_flow(
                ui,
                &[
                    (t("You"), YOU_COLOR),
                    (t("Teammate"), TEAMMATE_COLOR),
                    (t("Both"), BOTH_COLOR),
                ],
            );
            ui.dummy([0.0, 2.0 * s]);
        }
        for region in data.regions {
            let done = region
                .bosses
                .iter()
                .filter_map(|check| {
                    done_by(check.flag_id)
                        .color()
                        .map(|color| (t(&check.boss), color))
                })
                .collect::<Vec<_>>();
            if done.is_empty() {
                continue;
            }
            ui.text(t(&region.region_name));
            right_aligned(ui, &done.len().to_string(), hud.label_color);
            ui.indent();
            colored_flow(ui, &done);
            ui.unindent();
        }
        if done_total == 0 {
            ui.text_disabled(t("None yet."));
        }

        // ---- Shards ----
        ui.dummy([0.0, 6.0 * s]);
        section(
            ui,
            p,
            s,
            "SHARDS FOUND",
            Some((&data.shards_held.to_string(), hud.label_color)),
        );
        for (number, found) in data.found_shards.iter().enumerate() {
            self.found_line(ui, &format!("{}.", number + 1), *found);
        }
        let untracked = (data.shards_held as usize).saturating_sub(data.found_shards.len());
        if untracked > 0 && !data.shards_exact {
            ui.text_disabled(match untracked {
                1 => t("1 found before the overlay was watching").to_string(),
                n => t_with("{0} found before the overlay was watching", n),
            });
        } else if data.shards_held == 0 {
            ui.text_disabled(t("None yet."));
        }

        // ---- O Mother ----
        ui.dummy([0.0, 6.0 * s]);
        let status = match (data.o_mother_set_up, data.o_mother_found) {
            (false, _) => ("NOT SET UP", MUTED),
            (true, Some(_)) => ("FOUND", hud.label_color),
            (true, None) => ("NOT YET", MUTED),
        };
        section(ui, p, s, "O MOTHER", Some(status));
        match (data.o_mother_set_up, data.o_mother_found) {
            (false, _) => ui.text_disabled_wrapped(t(
                "Add o_mother_flag or o_mother_item_id under [summary] in overlay_config.toml.",
            )),
            (true, Some(found)) => self.found_line(ui, "", found),
            (true, None) => ui.text_disabled(t("Not found yet.")),
        }
    }

    /// "1.  Ghostflame Dragon   Northern Lake \u{b7} Gravesite Plain"
    fn found_line(&self, ui: &Ui, prefix: &str, found: FoundAt) {
        if !prefix.is_empty() {
            ui.text_disabled(prefix);
            ui.same_line();
        }
        match found {
            FoundAt::Check(flag) => match self.by_flag.get(&flag) {
                Some((check, place, region)) => {
                    ui.text(t(check));
                    ui.same_line();
                    let region = t(region);
                    let place = if place.is_empty() {
                        region.to_string()
                    } else {
                        format!("{} \u{b7} {region}", t(place))
                    };
                    ui.text_disabled_wrapped(place);
                }
                // A check that's no longer in the list (the data file changed).
                None => ui.text_disabled(format!("Check {flag}")),
            },
            FoundAt::Unknown => {
                ui.text_disabled(t("Unknown spot (no check finished nearby)"));
            }
        }
    }
}

/// Wrapped grey text. (imgui-rs has text_disabled and text_wrapped, not both.)
trait DisabledWrapped {
    fn text_disabled_wrapped(&self, text: impl AsRef<str>);
}

impl DisabledWrapped for Ui {
    fn text_disabled_wrapped(&self, text: impl AsRef<str>) {
        let grey = unsafe { (*sys::igGetStyle()).Colors[sys::ImGuiCol_TextDisabled as usize] };
        let _grey = self.push_style_color(StyleColor::Text, [grey.x, grey.y, grey.z, grey.w]);
        self.text_wrapped(text);
    }
}

fn is_done(flags: &HashMap<i32, bool>, flag: i32) -> bool {
    flags.get(&flag).copied().unwrap_or(false)
}

/// (done, total) over every check in the list.
fn count(regions: &[RegionData], flags: &HashMap<i32, bool>) -> (usize, usize) {
    regions
        .iter()
        .flat_map(|region| region.bosses.iter())
        .fold((0, 0), |(done, total), check| {
            (done + usize::from(is_done(flags, check.flag_id)), total + 1)
        })
}

/// Names in a row, each in its own colour, separated by dots, wrapping onto
/// new lines like `text_wrapped` does. (ImGui can't wrap a line made of
/// differently coloured pieces by itself, so this measures each name.)
fn colored_flow(ui: &Ui, items: &[(&str, [f32; 3])]) {
    const SEPARATOR: &str = "  \u{b7}  ";
    let start_x = ui.cursor_pos()[0];
    let right = ui.window_content_region_max()[0];
    let separator_width = ui.calc_text_size(SEPARATOR)[0];
    let mut x = start_x;
    for (index, (text, color)) in items.iter().enumerate() {
        let width = ui.calc_text_size(text)[0];
        if index > 0 {
            if x + separator_width + width > right {
                // Doesn't fit: this name starts a new line.
                x = start_x;
            } else {
                ui.same_line_with_spacing(0.0, 0.0);
                ui.text_disabled(SEPARATOR);
                ui.same_line_with_spacing(0.0, 0.0);
                x += separator_width;
            }
        }
        ui.text_colored(with_alpha(*color, 1.0), text);
        x += width;
    }
}

fn with_alpha(color: [f32; 3], alpha: f32) -> [f32; 4] {
    [color[0], color[1], color[2], alpha]
}

/// Text at the right edge of the line just drawn (on the same line).
fn right_aligned(ui: &Ui, text: &str, color: [f32; 3]) {
    let width = ui.calc_text_size(text)[0];
    let right = ui.window_content_region_max()[0];
    ui.same_line_with_pos((right - width).max(0.0));
    ui.text_colored(with_alpha(color, 1.0), text);
}

/// The menu's title line: big spaced caps on the left, a number on the right,
/// then a thin gold line.
fn title(
    ui: &Ui,
    p: &Painter,
    s: f32,
    text: &str,
    color: [f32; 3],
    right: &str,
    right_color: [f32; 3],
) {
    let size = TITLE_SIZE * s;
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0];
    p.spaced(size, [x, y], color, t(text));
    p.text_right(size, x + width, y, right_color, right);
    let line_y = y + size * 1.45;
    p.fill(
        [x, line_y],
        [x + width, line_y + s.max(1.0)],
        pack(GOLD_LINE, 0.35),
    );
    ui.dummy([width, size * 1.45 + 6.0 * s]);
}

/// A section heading inside a view: small spaced grey caps, optional value
/// (in its own colour) on the right.
fn section(ui: &Ui, p: &Painter, s: f32, text: &str, right: Option<(&str, [f32; 3])>) {
    let size = CARD_TITLE_SIZE * s;
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0];
    p.spaced(size, [x, y], MUTED, t(text));
    if let Some((right, color)) = right {
        p.text_right(size, x + width, y, color, t(right));
    }
    ui.dummy([width, size * 1.5]);
}

/// The keys, at the bottom: "= CLOSE   0 SUMMARY".
fn key_hint(ui: &Ui, p: &Painter, s: f32, view: MenuView, data: &MenuData) {
    let mut parts = Vec::new();
    if let Some(key) = data.close_key {
        parts.push(format!("{} {}", key.trim().to_uppercase(), t("CLOSE")));
    }
    if let Some(key) = data.summary_key {
        let other = match view {
            MenuView::Checks => "SUMMARY",
            MenuView::Summary => "CHECKS",
        };
        parts.push(format!("{} {}", key.trim().to_uppercase(), t(other)));
    }
    if parts.is_empty() {
        return;
    }
    ui.dummy([0.0, 4.0 * s]);
    let size = CARD_TITLE_SIZE * s;
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0];
    let text = p.fit(size, &parts.join("    "), width);
    p.text(size, [x, y], MUTED, &text);
    ui.dummy([width, size * 1.4]);
}

#[cfg(test)]
mod tests {
    use super::{DoneBy, MENU_FONT_SIZES, MIN_HEIGHT, closest_size, menu_rect};

    #[test]
    fn who_did_a_check() {
        assert_eq!(DoneBy::of(false, false), DoneBy::Nobody);
        assert_eq!(DoneBy::of(true, false), DoneBy::You);
        assert_eq!(DoneBy::of(false, true), DoneBy::Teammate);
        assert_eq!(DoneBy::of(true, true), DoneBy::Both);
        assert_eq!(DoneBy::Nobody.color(), None);
        assert_ne!(DoneBy::You.color(), DoneBy::Teammate.color());
        assert_ne!(DoneBy::Teammate.color(), DoneBy::Both.color());
    }

    #[test]
    fn list_text_scales_with_the_screen() {
        let pick = |wanted: f32| MENU_FONT_SIZES[closest_size(&MENU_FONT_SIZES, wanted).unwrap()];
        assert_eq!(pick(20.0), 20.0); // 1080p
        assert_eq!(pick(20.0 * 1440.0 / 1080.0), 27.0); // 1440p (26.7)
        assert_eq!(pick(40.0), 40.0); // 4K
        assert_eq!(pick(13.0), 13.0);
        assert_eq!(pick(13.6), 14.0); // rounds up rather than stretch a smaller font
        assert_eq!(closest_size(&[], 20.0), None);
    }

    const HUD_MIN: [f32; 2] = [1450.0, 0.0];
    const HUD_MAX: [f32; 2] = [1920.0, 187.0];
    const DISPLAY: [f32; 2] = [1920.0, 1080.0];

    #[test]
    fn sits_under_a_top_hud_without_touching_it() {
        let (pos, size) = menu_rect(HUD_MIN, HUD_MAX, DISPLAY, true, 1.0, 400.0);
        assert_eq!(pos, [1450.0, 195.0]);
        assert_eq!(size, [470.0, 400.0]);
        assert!(pos[1] > HUD_MAX[1]);
    }

    #[test]
    fn stops_short_of_the_bottom_and_scrolls_instead() {
        let (pos, size) = menu_rect(HUD_MIN, HUD_MAX, DISPLAY, true, 1.0, 5000.0);
        assert_eq!(pos[1] + size[1], 1080.0 - 12.0);
    }

    #[test]
    fn grows_to_fit_but_never_below_the_minimum() {
        let (_, size) = menu_rect(HUD_MIN, HUD_MAX, DISPLAY, true, 1.0, 0.0);
        assert_eq!(size[1], MIN_HEIGHT);
    }

    #[test]
    fn sits_above_a_bottom_hud() {
        let hud_min = [0.0, 893.0];
        let hud_max = [470.0, 1080.0];
        let (pos, size) = menu_rect(hud_min, hud_max, DISPLAY, false, 1.0, 300.0);
        assert_eq!(pos, [0.0, 893.0 - 8.0 - 300.0]);
        assert!(pos[1] + size[1] < hud_min[1]);
    }

    #[test]
    fn scales_with_the_hud() {
        let (pos, _) = menu_rect(
            [2900.0, 0.0],
            [3840.0, 374.0],
            [3840.0, 2160.0],
            true,
            2.0,
            100.0,
        );
        assert_eq!(pos[1], 374.0 + 16.0);
    }
}