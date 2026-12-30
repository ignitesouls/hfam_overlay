//! Medals: when you beat the final boss, the website compares your in-game
//! time with the time an organizer set on the same seed (Author, Gold, Silver
//! or Bronze Medal) and says which one you earned in its reply (competition.rs).
//!
//! The overlay shows it big for a few seconds, then small in the HUD's header:
//!
//!   ┌──────────────────────────────┐
//!   │  (medal)  GOLD MEDAL         │
//!   │           FIRST FINISHER     │
//!   │           2:31:08            │
//!   └──────────────────────────────┘
//!
//! The two pictures are "award" and "medal" from Font Awesome Free 6
//! (https://fontawesome.com), CC BY 4.0. They're white; the colours are ours,
//! the same as on the website.

use std::time::{Duration, Instant};

use hudhook::RenderContext;
use imgui::{FontId, Ui, sys};

use crate::overlay::{
    config::HudConfig,
    hud::{
        GOLD_LINE, PANEL_BORDER_ALPHA, PANEL_FILL, PANEL_ROUNDING, Painter, font_pointers,
        format_igt, hud_scale, pack,
    },
    icons::{LoadedIcon, load_png_bytes},
    language::t,
};

/// How long the big one stays on screen.
pub const TOAST_TIME: Duration = Duration::from_secs(12);

const AWARD_PNG: &[u8] = include_bytes!("../../assets/medals/award.png");
const MEDAL_PNG: &[u8] = include_bytes!("../../assets/medals/medal.png");

// ---- The big one, in 1080p pixels ----
/// Distance from the top of the screen.
const TOAST_TOP: f32 = 96.0;
const TOAST_PAD: f32 = 20.0;
const TOAST_ICON: f32 = 64.0;
const TOAST_ICON_GAP: f32 = 18.0;
const TOAST_NAME: f32 = 28.0;
const TOAST_LINE: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Medal {
    Author,
    Gold,
    Silver,
    Bronze,
}

impl Medal {
    /// The website's name for it. None for one this version doesn't know.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "author" => Some(Self::Author),
            "gold" => Some(Self::Gold),
            "silver" => Some(Self::Silver),
            "bronze" => Some(Self::Bronze),
            _ => None,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Author => "AUTHOR MEDAL",
            Self::Gold => "GOLD MEDAL",
            Self::Silver => "SILVER MEDAL",
            Self::Bronze => "BRONZE MEDAL",
        }
    }

    /// The same colours as src/styles/medals.css on the website.
    pub fn color(self) -> [f32; 3] {
        match self {
            Self::Author => [0.373, 0.808, 0.604], // #5fce9a
            Self::Gold => [0.925, 0.737, 0.298],   // #ecbc4c
            Self::Silver => [0.788, 0.820, 0.855], // #c9d1da
            Self::Bronze => [0.816, 0.541, 0.345], // #d08a58
        }
    }
}

/// The medal you earned on this seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EarnedMedal {
    pub medal: Medal,
    /// True if you beat the final boss before your teammate did.
    pub first_finisher: bool,
}

/// The two pictures, once uploaded to the graphics card.
pub struct MedalIcons {
    award: Option<LoadedIcon>,
    medal: Option<LoadedIcon>,
}

impl MedalIcons {
    pub fn load(ctx: &mut dyn RenderContext) -> Self {
        Self {
            award: load_png_bytes("award.png (built in)", AWARD_PNG, ctx),
            medal: load_png_bytes("medal.png (built in)", MEDAL_PNG, ctx),
        }
    }

    pub fn get(&self, medal: Medal) -> Option<&LoadedIcon> {
        match medal {
            Medal::Author => self.award.as_ref(),
            _ => self.medal.as_ref(),
        }
    }
}

/// Whether the big one is still showing.
pub fn toast_visible(earned_at: Option<Instant>, now: Instant) -> bool {
    earned_at.is_some_and(|at| now.saturating_duration_since(at) < TOAST_TIME)
}

/// Draws the big one, in the middle near the top of the screen.
pub fn draw_toast(
    ui: &Ui,
    fonts: &[(f32, FontId)],
    icons: Option<&MedalIcons>,
    config: &HudConfig,
    earned: EarnedMedal,
    finish_igt_ms: Option<u64>,
) {
    let fonts = font_pointers(ui, fonts);
    if fonts.is_empty() {
        return;
    }
    let display = ui.io().display_size;
    let s = hud_scale(display, config);
    let p = Painter::new(unsafe { sys::igGetForegroundDrawList() }, fonts, s);

    let name = t(earned.medal.title());
    let place = t(if earned.first_finisher {
        "FIRST FINISHER"
    } else {
        "SECOND FINISHER"
    });
    let time = finish_igt_ms.map(format_igt);

    // ---- How big it has to be ----
    let icon_size = TOAST_ICON * s;
    let line_height = TOAST_LINE * s * 1.35;
    let text_width = p
        .measure(TOAST_NAME * s, name)
        .max(p.measure(TOAST_LINE * s, place));
    let width = TOAST_PAD * s * 2.0 + icon_size + TOAST_ICON_GAP * s + text_width;
    let text_height = TOAST_NAME * s * 1.2 + line_height * 2.0;
    let height = TOAST_PAD * s * 2.0 + text_height.max(icon_size);
    let left = (display[0] - width) / 2.0;
    let top = TOAST_TOP * s;

    p.rect(
        [left, top],
        [left + width, top + height],
        pack(PANEL_FILL, config.panel_opacity.max(0.85)),
        pack(GOLD_LINE, PANEL_BORDER_ALPHA),
        PANEL_ROUNDING * s,
        2.0 * s,
    );

    // ---- The picture ----
    let color = earned.medal.color();
    let icon_left = left + TOAST_PAD * s;
    if let Some(icon) = icons.and_then(|icons| icons.get(earned.medal)) {
        let icon_width = icon.width_for_height(icon_size);
        p.image(
            icon,
            [
                // "award" is narrower than "medal": keep both in the middle of the same space.
                icon_left + (icon_size - icon_width) / 2.0,
                top + (height - icon_size) / 2.0,
            ],
            icon_size,
            color,
        );
    }

    // ---- The three lines ----
    let text_left = icon_left + icon_size + TOAST_ICON_GAP * s;
    let mut y = top + (height - text_height) / 2.0;
    p.text(TOAST_NAME * s, [text_left, y], color, name);
    y += TOAST_NAME * s * 1.2;
    p.text(TOAST_LINE * s, [text_left, y], config.label_color, place);
    y += line_height;
    if let Some(time) = time {
        p.text(TOAST_LINE * s, [text_left, y], config.value_color, &time);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Medal, TOAST_TIME, toast_visible};

    #[test]
    fn reads_the_websites_names() {
        assert_eq!(Medal::from_name("author"), Some(Medal::Author));
        assert_eq!(Medal::from_name("bronze"), Some(Medal::Bronze));
        assert_eq!(Medal::from_name("platinum"), None);
    }

    #[test]
    fn the_big_one_goes_away_by_itself() {
        let now = Instant::now();
        assert!(!toast_visible(None, now));
        assert!(toast_visible(Some(now), now + Duration::from_secs(5)));
        assert!(!toast_visible(Some(now), now + TOAST_TIME));
    }
}
