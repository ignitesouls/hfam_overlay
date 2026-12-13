//! Where your shards and O Mother were found, for the checks summary
//! (overlay/checks_menu.rs).
//!
//! The game doesn't record where an item came from, so the overlay works it
//! out while you play: when your shard count goes up (or O Mother appears),
//! it's credited to the check you finished just before. Checks and items
//! normally land within a second of each other (picking up an item and its
//! check flag happen together; a boss reward comes with the kill).
//!
//!   - A shard with no check finished in the last minute waits a few seconds
//!     for one (the two can be read a moment apart), then is marked "unknown".
//!   - Big jumps (loading a save, many checks at once) are never credited.
//!   - Shards you already had when the overlay started can't be placed; the
//!     summary counts them separately.
//!
//! The list is saved to `hfam_found.txt` next to the DLL after every change,
//! so a game restart keeps it. It belongs to one seed: a different seed (or a
//! new character with fewer shards) starts it again.
//!
//! This file only uses the standard library, so its tests run anywhere.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// How long after finishing a check a shard is still credited to it.
const LOOKBACK: Duration = Duration::from_secs(60);
/// How long a shard with no recent check waits for one before it's "unknown".
const PENDING_WAIT: Duration = Duration::from_secs(10);
/// More new checks or shards than this in one go is a load, not play.
const BURST: usize = 3;
/// After the game starts counting time, wait this long before trusting the
/// numbers (the save's flags and inventory arrive over a few frames).
const SETTLE: Duration = Duration::from_secs(2);

/// Where one item was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoundAt {
    /// The check (its flag ID, as in the checks list) finished just before.
    Check(i32),
    /// No check finished nearby, or it was found before the overlay was watching.
    Unknown,
}

/// What's saved in hfam_found.txt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoundLog {
    /// Which seed this list belongs to.
    pub seed: String,
    /// One entry per shard, in the order they were found.
    pub shards: Vec<FoundAt>,
    /// None = not found yet.
    pub o_mother: Option<FoundAt>,
}

impl FoundLog {
    fn to_text(&self) -> String {
        let place = |found: &FoundAt| match found {
            FoundAt::Check(flag) => flag.to_string(),
            FoundAt::Unknown => "unknown".to_string(),
        };
        let mut text = String::from(
            "# hfam_overlay: where your shards and O Mother were found.\n\
             # Safe to delete; it starts again for each seed.\n",
        );
        text.push_str(&format!("seed={}\n", self.seed.replace('\n', " ")));
        for shard in &self.shards {
            text.push_str(&format!("shard={}\n", place(shard)));
        }
        if let Some(o_mother) = &self.o_mother {
            text.push_str(&format!("o_mother={}\n", place(o_mother)));
        }
        text
    }

    /// Reads the saved text. Lines it doesn't understand are skipped.
    fn from_text(text: &str) -> Self {
        let place = |value: &str| match value.trim().parse::<i32>() {
            Ok(flag) => FoundAt::Check(flag),
            Err(_) => FoundAt::Unknown,
        };
        let mut log = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key.trim() {
                "seed" => log.seed = value.trim().to_string(),
                "shard" => log.shards.push(place(value)),
                "o_mother" => log.o_mother = Some(place(value)),
                _ => {}
            }
        }
        log
    }
}

/// One reading of the game, taken every frame.
pub struct Observation<'a> {
    /// Every check's flag: true = done. (Great Rune flags left out.)
    pub flags: &'a HashMap<i32, bool>,
    /// Shards in your inventory.
    pub shards: u32,
    /// Whether you have O Mother. None = the overlay can't tell (not set up,
    /// or the game is loading).
    pub o_mother: Option<bool>,
    /// In-game time in milliseconds (0 = not in a save yet).
    pub igt_ms: u64,
}

/// A check finished while the overlay was watching.
struct RecentCheck {
    flag: i32,
    at: Instant,
    gave_shard: bool,
    gave_o_mother: bool,
}

/// What things looked like at the last reading, once the numbers can be trusted.
struct Baseline {
    done: HashSet<i32>,
    shards: u32,
    o_mother: Option<bool>,
}

pub struct FoundTracker {
    log: FoundLog,
    /// Where the list is saved (None in tests).
    path: Option<PathBuf>,
    baseline: Option<Baseline>,
    /// When the in-game clock was first seen running in this save.
    clock_seen: Option<Instant>,
    last_igt: u64,
    recent: Vec<RecentCheck>,
    /// Shards waiting for a check (when each was seen).
    pending_shards: Vec<Instant>,
    pending_o_mother: Option<Instant>,
}

impl FoundTracker {
    /// Loads the saved list from `folder` if it's for `seed`; otherwise starts a new one.
    pub fn load(folder: &Path, seed: &str) -> Self {
        let path = folder.join("hfam_found.txt");
        let saved = fs::read_to_string(&path)
            .map(|text| FoundLog::from_text(&text))
            .unwrap_or_default();
        let mut tracker = Self::new(seed);
        if saved.seed == tracker.log.seed {
            tracker.log = saved;
        }
        tracker.path = Some(path);
        tracker
    }

    fn new(seed: &str) -> Self {
        Self {
            log: FoundLog {
                seed: seed.trim().replace('\n', " "),
                ..FoundLog::default()
            },
            path: None,
            baseline: None,
            clock_seen: None,
            last_igt: 0,
            recent: Vec::new(),
            pending_shards: Vec::new(),
            pending_o_mother: None,
        }
    }

    /// Shards found while the overlay was watching, in order.
    pub fn shards(&self) -> &[FoundAt] {
        &self.log.shards
    }

    /// Where O Mother was found (None = not found yet).
    pub fn o_mother(&self) -> Option<FoundAt> {
        self.log.o_mother
    }

    /// Takes one reading. Saves the list if anything was added.
    pub fn observe(&mut self, now: Instant, reading: &Observation) {
        if self.update(now, reading) {
            self.save();
        }
    }

    fn save(&self) {
        if let Some(path) = &self.path {
            // Best effort: a failed save only loses the list on restart.
            let _ = fs::write(path, self.log.to_text());
        }
    }

    /// The whole decision. Returns true when the list changed.
    fn update(&mut self, now: Instant, reading: &Observation) -> bool {
        // ---- Is a save loaded and settled? ----
        if reading.igt_ms == 0 || reading.igt_ms < self.last_igt {
            // Main menu, or a different/older save: start trusting again later.
            self.last_igt = reading.igt_ms;
            self.clock_seen = None;
            self.baseline = None;
            return false;
        }
        self.last_igt = reading.igt_ms;
        let clock_seen = *self.clock_seen.get_or_insert(now);
        if now.duration_since(clock_seen) < SETTLE {
            return false;
        }

        let done_now = reading
            .flags
            .iter()
            .filter(|&(_, &done)| done)
            .map(|(&flag, _)| flag)
            .collect::<HashSet<_>>();

        let Some(baseline) = self.baseline.as_mut() else {
            // First trustworthy reading: remember it, and fix up the saved
            // list if this save has fewer shards (or no O Mother).
            let mut changed = false;
            if (reading.shards as usize) < self.log.shards.len() {
                self.log.shards.truncate(reading.shards as usize);
                changed = true;
            }
            match (reading.o_mother, self.log.o_mother) {
                (Some(false), Some(_)) => {
                    self.log.o_mother = None;
                    changed = true;
                }
                (Some(true), None) => {
                    // Had it before the overlay was watching.
                    self.log.o_mother = Some(FoundAt::Unknown);
                    changed = true;
                }
                _ => {}
            }
            self.baseline = Some(Baseline {
                done: done_now,
                shards: reading.shards,
                o_mother: reading.o_mother,
            });
            self.recent.clear();
            self.pending_shards.clear();
            self.pending_o_mother = None;
            return changed;
        };

        let mut changed = false;

        // ---- Newly finished checks ----
        let new_checks = done_now
            .difference(&baseline.done)
            .copied()
            .collect::<Vec<_>>();
        if new_checks.len() <= BURST {
            for flag in new_checks {
                self.recent.push(RecentCheck {
                    flag,
                    at: now,
                    gave_shard: false,
                    gave_o_mother: false,
                });
            }
        }
        baseline.done = done_now;
        self.recent
            .retain(|check| now.duration_since(check.at) <= LOOKBACK + PENDING_WAIT);

        // ---- Items that were waiting for a check ----
        let mut still_waiting = Vec::new();
        for seen in std::mem::take(&mut self.pending_shards) {
            if let Some(check) = self
                .recent
                .iter_mut()
                .rev()
                .find(|check| !check.gave_shard && check.at >= seen)
            {
                check.gave_shard = true;
                self.log.shards.push(FoundAt::Check(check.flag));
                changed = true;
            } else if now.duration_since(seen) >= PENDING_WAIT {
                self.log.shards.push(FoundAt::Unknown);
                changed = true;
            } else {
                still_waiting.push(seen);
            }
        }
        self.pending_shards = still_waiting;
        if let Some(seen) = self.pending_o_mother {
            if let Some(check) = self
                .recent
                .iter_mut()
                .rev()
                .find(|check| !check.gave_o_mother && check.at >= seen)
            {
                check.gave_o_mother = true;
                self.log.o_mother = Some(FoundAt::Check(check.flag));
                self.pending_o_mother = None;
                changed = true;
            } else if now.duration_since(seen) >= PENDING_WAIT {
                self.log.o_mother = Some(FoundAt::Unknown);
                self.pending_o_mother = None;
                changed = true;
            }
        }

        // ---- New shards ----
        let gained = reading.shards.saturating_sub(baseline.shards) as usize;
        if gained > 0 && gained <= BURST {
            for _ in 0..gained {
                // The latest check in the last minute that hasn't given a shard yet.
                match self
                    .recent
                    .iter_mut()
                    .rev()
                    .find(|check| !check.gave_shard && now.duration_since(check.at) <= LOOKBACK)
                {
                    Some(check) => {
                        check.gave_shard = true;
                        self.log.shards.push(FoundAt::Check(check.flag));
                        changed = true;
                    }
                    None => self.pending_shards.push(now),
                }
            }
        }
        // Fewer shards (used up, or a reload) just moves the starting point.
        baseline.shards = reading.shards;

        // ---- O Mother ----
        if reading.o_mother == Some(true)
            && baseline.o_mother == Some(false)
            && self.log.o_mother.is_none()
            && self.pending_o_mother.is_none()
        {
            match self
                .recent
                .iter_mut()
                .rev()
                .find(|check| !check.gave_o_mother && now.duration_since(check.at) <= LOOKBACK)
            {
                Some(check) => {
                    check.gave_o_mother = true;
                    self.log.o_mother = Some(FoundAt::Check(check.flag));
                    changed = true;
                }
                None => self.pending_o_mother = Some(now),
            }
        }
        if reading.o_mother.is_some() {
            baseline.o_mother = reading.o_mother;
        }

        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays a little scene: each step is (seconds after start, done flags, shards, o_mother).
    struct Scene {
        tracker: FoundTracker,
        start: Instant,
        flags: HashMap<i32, bool>,
    }

    impl Scene {
        fn new(checks: &[i32]) -> Self {
            Self {
                tracker: FoundTracker::new("Seed 1"),
                start: Instant::now(),
                flags: checks.iter().map(|&flag| (flag, false)).collect(),
            }
        }

        fn at(&mut self, seconds: f32, done: &[i32], shards: u32, o_mother: Option<bool>) {
            for &flag in done {
                self.flags.insert(flag, true);
            }
            let now = self.start + Duration::from_secs_f32(seconds);
            let reading = Observation {
                flags: &self.flags,
                shards,
                o_mother,
                igt_ms: 10_000 + (seconds * 1000.0) as u64,
            };
            self.tracker.update(now, &reading);
        }

        /// Settles: loads the save and waits out SETTLE.
        fn settled(checks: &[i32], shards: u32, o_mother: Option<bool>) -> Self {
            let mut scene = Self::new(checks);
            scene.at(0.0, &[], shards, o_mother);
            scene.at(3.0, &[], shards, o_mother);
            scene
        }
    }

    #[test]
    fn a_shard_is_credited_to_the_check_just_finished() {
        let mut scene = Scene::settled(&[10, 20, 30], 0, Some(false));
        scene.at(10.0, &[20], 0, Some(false));
        scene.at(10.1, &[], 1, Some(false));
        assert_eq!(scene.tracker.shards(), [FoundAt::Check(20)]);
    }

    #[test]
    fn a_shard_read_a_moment_before_its_check_waits_for_it() {
        let mut scene = Scene::settled(&[10, 20], 0, Some(false));
        scene.at(10.0, &[], 1, Some(false));
        assert!(scene.tracker.shards().is_empty());
        scene.at(10.2, &[10], 1, Some(false));
        assert_eq!(scene.tracker.shards(), [FoundAt::Check(10)]);
    }

    #[test]
    fn a_shard_with_no_check_nearby_is_unknown() {
        let mut scene = Scene::settled(&[10], 0, Some(false));
        scene.at(10.0, &[], 1, Some(false));
        scene.at(25.0, &[], 1, Some(false));
        assert_eq!(scene.tracker.shards(), [FoundAt::Unknown]);
    }

    #[test]
    fn an_old_check_is_not_credited() {
        let mut scene = Scene::settled(&[10], 0, Some(false));
        scene.at(10.0, &[10], 0, Some(false));
        scene.at(200.0, &[], 1, Some(false));
        scene.at(220.0, &[], 1, Some(false));
        assert_eq!(scene.tracker.shards(), [FoundAt::Unknown]);
    }

    #[test]
    fn one_check_gives_one_shard_but_can_also_give_o_mother() {
        let mut scene = Scene::settled(&[10, 20], 0, Some(false));
        scene.at(10.0, &[10], 1, Some(true));
        // A second shard later with no new check isn't pinned on check 10.
        scene.at(30.0, &[], 2, Some(true));
        scene.at(45.0, &[], 2, Some(true));
        assert_eq!(
            scene.tracker.shards(),
            [FoundAt::Check(10), FoundAt::Unknown]
        );
        assert_eq!(scene.tracker.o_mother(), Some(FoundAt::Check(10)));
    }

    #[test]
    fn loading_a_save_is_not_play() {
        let mut scene = Scene::new(&[10, 20, 30, 40, 50]);
        // The save arrives: checks done and shards in the bag at once.
        scene.at(0.0, &[10, 20, 30, 40], 3, Some(true));
        scene.at(3.0, &[], 3, Some(true));
        assert!(scene.tracker.shards().is_empty());
        // O Mother was already owned: found, place unknown.
        assert_eq!(scene.tracker.o_mother(), Some(FoundAt::Unknown));
        // Normal play afterwards is tracked.
        scene.at(20.0, &[50], 4, Some(true));
        assert_eq!(scene.tracker.shards(), [FoundAt::Check(50)]);
    }

    #[test]
    fn many_checks_at_once_are_not_credited() {
        let mut scene = Scene::settled(&[1, 2, 3, 4, 5], 0, Some(false));
        scene.at(10.0, &[1, 2, 3, 4], 1, Some(false));
        scene.at(25.0, &[], 1, Some(false));
        assert_eq!(scene.tracker.shards(), [FoundAt::Unknown]);
    }

    #[test]
    fn a_new_character_clears_the_list() {
        let mut scene = Scene::settled(&[10], 0, Some(false));
        scene.at(10.0, &[10], 1, Some(true));
        assert_eq!(scene.tracker.shards().len(), 1);
        // Back to the menu (time 0), then a fresh character.
        scene.flags.insert(10, false);
        let now = scene.start + Duration::from_secs(60);
        let menu = Observation {
            flags: &scene.flags,
            shards: 0,
            o_mother: Some(false),
            igt_ms: 0,
        };
        scene.tracker.update(now, &menu);
        for second in [61, 64] {
            let now = scene.start + Duration::from_secs(second);
            let fresh = Observation {
                flags: &scene.flags,
                shards: 0,
                o_mother: Some(false),
                igt_ms: 500 + second,
            };
            scene.tracker.update(now, &fresh);
        }
        assert!(scene.tracker.shards().is_empty());
        assert_eq!(scene.tracker.o_mother(), None);
    }

    #[test]
    fn o_mother_not_set_up_is_never_recorded() {
        let mut scene = Scene::settled(&[10], 0, None);
        scene.at(10.0, &[10], 0, None);
        scene.at(30.0, &[], 0, None);
        assert_eq!(scene.tracker.o_mother(), None);
    }

    #[test]
    fn the_saved_text_round_trips() {
        let log = FoundLog {
            seed: "HFaM Seed 3".to_string(),
            shards: vec![FoundAt::Check(2045440800), FoundAt::Unknown],
            o_mother: Some(FoundAt::Check(20007510)),
        };
        assert_eq!(FoundLog::from_text(&log.to_text()), log);
        assert_eq!(
            FoundLog::from_text("rubbish\nseed=x\n"),
            FoundLog {
                seed: "x".to_string(),
                ..FoundLog::default()
            }
        );
    }

    #[test]
    fn a_saved_list_for_another_seed_is_ignored() {
        let folder = std::env::temp_dir().join(format!("hfam_found_test_{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let log = FoundLog {
            seed: "Old seed".to_string(),
            shards: vec![FoundAt::Unknown],
            o_mother: None,
        };
        fs::write(folder.join("hfam_found.txt"), log.to_text()).unwrap();
        assert!(FoundTracker::load(&folder, "New seed").shards().is_empty());
        assert_eq!(
            FoundTracker::load(&folder, "Old seed").shards(),
            [FoundAt::Unknown]
        );
        let _ = fs::remove_dir_all(folder);
    }
}