//! The overlay in French.
//!
//! All texts in the code stay English. Wherever one is drawn it goes through
//! `t("...")`, which gives back the French from assets/french.json while the
//! overlay is in French, or the English itself. A text that isn't in that file
//! simply stays English.
//!
//! The language comes from the website's Settings page (competition.rs), unless
//! `[common] language` in overlay_config.toml says otherwise.
//!
//! To fix a translation: change the right-hand side in assets/french.json and
//! build again. Only use letters with ordinary French accents: the HUD's font
//! has no "oe" as one letter.

use std::{
    collections::HashMap,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

/// "English": "French", built into the DLL so there's no extra file to ship.
const FRENCH_FILE: &str = include_str!("../../assets/french.json");

static IS_FRENCH: AtomicBool = AtomicBool::new(false);

fn french() -> &'static HashMap<String, String> {
    static TEXTS: OnceLock<HashMap<String, String>> = OnceLock::new();
    // A broken file would only mean English texts (and the test below fails).
    TEXTS.get_or_init(|| serde_json::from_str(FRENCH_FILE).unwrap_or_default())
}

/// Whether to use French. `setting` is `[common] language` ("" = not set),
/// `website` is what the website's Settings page says ("en" or "fr").
pub fn wants_french(setting: &str, website: Option<&str>) -> bool {
    let setting = setting.trim();
    if setting.is_empty() {
        website == Some("fr")
    } else {
        setting.to_ascii_lowercase().starts_with("fr") // "frafr", like the data folders
    }
}

/// Called every frame by ui.rs, so a change shows straight away.
pub fn set_french(on: bool) {
    IS_FRENCH.store(on, Ordering::Relaxed);
}

/// The text in the overlay's language.
pub fn t(english: &str) -> &str {
    if IS_FRENCH.load(Ordering::Relaxed) {
        translate(english)
    } else {
        english
    }
}

/// A text with a gap: `t_with("{0} LEFT", 5)` is "5 LEFT" or "5 RESTANTS".
pub fn t_with(english: &str, value: impl std::fmt::Display) -> String {
    t(english).replace("{0}", &value.to_string())
}

fn translate(english: &str) -> &str {
    french().get(english).map_or(english, String::as_str)
}

#[cfg(test)]
mod tests {
    use super::{french, translate, wants_french};

    #[test]
    fn the_settings_file_wins_over_the_website() {
        assert!(wants_french("", Some("fr")));
        assert!(!wants_french("", Some("en")));
        assert!(!wants_french("", None));
        assert!(wants_french("frafr", Some("en")));
        assert!(!wants_french("engus", Some("fr")));
    }

    #[test]
    fn unknown_texts_stay_english() {
        assert_eq!(translate("DEATHS"), "MORTS");
        assert_eq!(translate("Rakshasa"), "Rakshasa");
    }

    #[test]
    fn the_file_is_valid_and_the_fonts_can_draw_it() {
        assert!(french().len() > 50);
        for (english, french) in french() {
            assert_eq!(
                english.contains("{0}"),
                french.contains("{0}"),
                "gap missing: {english}"
            );
            // The fonts are prepared with the letters up to U+00FF.
            assert!(
                french.chars().all(|letter| (letter as u32) < 0x100),
                "letter the fonts don't have: {french}"
            );
        }
    }
}
