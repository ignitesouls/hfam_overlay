//! Spotting quit-outs, for the quit-out time penalty (`[penalty]` in
//! overlay_config.toml). Same idea as SpeedFog Racing's quit-out penalty.
//!
//! How a quit-out shows up: quitting to the main menu saves the game, but the
//! saved in-game time lags the running one by the fade-out (about 1-2 s). So
//! when the save is loaded again, the in-game time is a little LOWER than the
//! last time the overlay saw. Deaths, fast travel and fog walls also load,
//! but the in-game time never goes down for those.
//!
//! A big drop (a minute or more) is a different save, or an older backup:
//! no penalty for that.
//!
//! This file only uses the standard library, so its tests run anywhere.

/// An in-game time drop this big or bigger is another save, not a quit-out.
pub const MAX_QUIT_OUT_DROP_MS: u32 = 60_000;

#[derive(Default)]
pub struct QuitOutDetector {
    /// The in-game time at the last reading with a character loaded.
    last_igt: Option<u32>,
    /// A load (no character) happened since that reading.
    went_through_load: bool,
}

impl QuitOutDetector {
    /// Call every cycle with the in-game time while a character is loaded,
    /// or None during loading screens and the main menu. Returns true on the
    /// first reading after a quit-out: that's when to add the penalty.
    pub fn observe(&mut self, igt_while_loaded: Option<u32>) -> bool {
        let Some(igt) = igt_while_loaded else {
            if self.last_igt.is_some() {
                self.went_through_load = true;
            }
            return false;
        };
        let quit_out = self.went_through_load
            && self
                .last_igt
                .is_some_and(|last| igt < last && last - igt < MAX_QUIT_OUT_DROP_MS);
        self.went_through_load = false;
        self.last_igt = Some(igt);
        quit_out
    }

    /// Call after adding the penalty, with the new in-game time.
    pub fn penalty_added(&mut self, new_igt: u32) {
        self.last_igt = Some(new_igt);
    }
}

/// "+0.5S", "+2S": the penalty as the HUD shows it.
pub fn format_penalty(ms: u32) -> String {
    if ms.is_multiple_of(1000) {
        format!("+{}S", ms / 1000)
    } else {
        format!("+{:.1}S", ms as f32 / 1000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{QuitOutDetector, format_penalty};

    #[test]
    fn a_quit_out_is_a_small_drop_after_a_load() {
        let mut detector = QuitOutDetector::default();
        assert!(!detector.observe(Some(100_000)));
        assert!(!detector.observe(Some(101_500)));
        assert!(!detector.observe(None)); // main menu
        assert!(!detector.observe(None));
        assert!(detector.observe(Some(100_200))); // the save lags by the fade
        assert!(!detector.observe(Some(100_300))); // only once
    }

    #[test]
    fn deaths_and_fast_travel_are_not_quit_outs() {
        let mut detector = QuitOutDetector::default();
        detector.observe(Some(50_000));
        detector.observe(None);
        assert!(!detector.observe(Some(54_000)));
    }

    #[test]
    fn another_save_is_not_a_quit_out() {
        let mut detector = QuitOutDetector::default();
        detector.observe(Some(5_000_000));
        detector.observe(None);
        assert!(!detector.observe(Some(1_000_000)));
    }

    #[test]
    fn the_first_load_of_the_session_is_not_a_quit_out() {
        let mut detector = QuitOutDetector::default();
        assert!(!detector.observe(None));
        assert!(!detector.observe(Some(90_000)));
    }

    #[test]
    fn the_penalty_moves_the_baseline() {
        let mut detector = QuitOutDetector::default();
        detector.observe(Some(10_000));
        detector.observe(None);
        assert!(detector.observe(Some(9_000)));
        detector.penalty_added(9_500);
        detector.observe(None); // a death right after
        assert!(!detector.observe(Some(9_600)));
    }

    #[test]
    fn formats_the_penalty() {
        assert_eq!(format_penalty(500), "+0.5S");
        assert_eq!(format_penalty(2000), "+2S");
        assert_eq!(format_penalty(1500), "+1.5S");
    }
}