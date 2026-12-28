//! Which character belongs to this seed's run.
//!
//! Pressing "Continue" on the title screen can load an old character by
//! accident, and its checks, shards and time must not count for the run. So
//! the overlay remembers the characters that started on this seed, and names
//! the loaded one in every upload. The website has the last word: it answers
//! "wrong character" (HTTP status 412) for one that isn't part of the run,
//! and the HUD says so until the right one is loaded.
//!
//! How a character is recognised when it's loaded:
//!   - A brand new character has under a minute of in-game time.
//!   - A character we know comes back with nearly the same in-game time: a
//!     little less after a quit-out, up to a few minutes less after a crash,
//!     never clearly more. Its finished checks are ones we've already seen.
//!   - Anything else is unknown. If the website recognises it (after the seed
//!     was downloaded again, say), it's remembered from then on.
//!
//! The list is saved to `hfam_characters.txt` next to the DLL, also while
//! playing offline, so a restart or a late connection doesn't lose it.
//!
//! This file only uses the standard library, so its tests run anywhere.

use std::{
    collections::BTreeSet,
    collections::hash_map::RandomState,
    fs,
    hash::{BuildHasher, Hasher},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Under this much in-game time, a character has only just been made.
const NEW_CHARACTER_MS: u32 = 60_000;
/// A reload can lose this much in-game time (a crash loses the most).
const MAX_LOST_MS: u32 = 5 * 60_000;
/// A reload never gains time; this is only slack for the reading itself.
const MAX_GAINED_MS: u32 = 10_000;
/// The game needs a moment after a load before every check can be read.
const SETTLE_TIME: Duration = Duration::from_secs(10);
/// How often the in-game time is saved while playing.
const SAVE_EVERY: Duration = Duration::from_secs(5);

/// A character that belongs to this seed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Known {
    /// Our own random name for it (16 hex digits).
    key: String,
    igt_ms: u32,
    checks: BTreeSet<i32>,
}

/// The character that's loaded now.
#[derive(Debug)]
enum Current {
    /// None: main menu or loading screen.
    Nobody,
    /// One of ours (its place in `known`).
    Ours(usize),
    /// Not one of ours, as far as we know. It still gets a name, so the
    /// website can recognise it.
    Unknown {
        key: String,
        igt_ms: u32,
        checks: BTreeSet<i32>,
    },
}

pub struct RunCharacters {
    /// Where the list is saved (None in tests).
    path: Option<PathBuf>,
    /// The seed the list is for; empty when playing offline.
    seed: String,
    known: Vec<Known>,
    current: Current,
    /// Set while we're still making sure about the loaded character: when it
    /// was loaded, and the checks it should have.
    settling: Option<(Instant, BTreeSet<i32>)>,
    last_saved: Instant,
}

impl Default for RunCharacters {
    fn default() -> Self {
        Self::from_text("", "")
    }
}

impl RunCharacters {
    /// Loads the saved list from `folder`. `seed` is the seed's ID, or empty
    /// when offline. A list for another seed is ignored; one made offline is
    /// kept, so a run that started offline still counts once it's connected.
    pub fn load(folder: &Path, seed: &str) -> Self {
        let path = folder.join("hfam_characters.txt");
        let text = fs::read_to_string(&path).unwrap_or_default();
        let mut characters = Self::from_text(&text, seed);
        characters.path = Some(path);
        characters
    }

    fn from_text(text: &str, seed: &str) -> Self {
        let mut saved_seed = "";
        let mut known = Vec::new();
        for line in text.lines() {
            if let Some(name) = line.strip_prefix("seed ") {
                saved_seed = name.trim();
            } else if let Some(rest) = line.strip_prefix("character ") {
                known.extend(parse_character(rest));
            }
        }
        let seed = seed.trim();
        if !saved_seed.is_empty() && !seed.is_empty() && saved_seed != seed {
            known.clear();
        }
        Self {
            path: None,
            // Offline doesn't know the seed, so keep the name from before.
            seed: if seed.is_empty() { saved_seed } else { seed }.to_string(),
            known,
            current: Current::Nobody,
            settling: None,
            last_saved: Instant::now(),
        }
    }

    fn to_text(&self) -> String {
        let mut text = format!("seed {}\n", self.seed);
        for character in &self.known {
            let checks = character
                .checks
                .iter()
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(",");
            text.push_str(&format!(
                "character {} {} {checks}\n",
                character.key, character.igt_ms
            ));
        }
        text
    }

    fn save(&mut self, now: Instant) {
        self.last_saved = now;
        if let Some(path) = &self.path {
            // If it can't be written, the overlay still works for this session.
            let _ = fs::write(path, self.to_text());
        }
    }

    /// Call every cycle with the in-game time while a character is loaded, or
    /// None on the main menu and loading screens. Returns true when a
    /// different character than last time has just been loaded.
    pub fn observe_time(&mut self, now: Instant, igt_ms: Option<u32>) -> bool {
        let Some(igt_ms) = igt_ms else {
            if !matches!(self.current, Current::Nobody) {
                self.save(now);
                self.current = Current::Nobody;
                self.settling = None;
            }
            return false;
        };
        match &mut self.current {
            Current::Nobody => {
                self.recognise(now, igt_ms);
                return true;
            }
            Current::Ours(index) => {
                self.known[*index].igt_ms = igt_ms;
                if now.duration_since(self.last_saved) >= SAVE_EVERY {
                    self.save(now);
                }
            }
            Current::Unknown {
                igt_ms: unknown_igt,
                ..
            } => *unknown_igt = igt_ms,
        }
        false
    }

    /// A character has just been loaded: which one is it, going by its time?
    fn recognise(&mut self, now: Instant, igt_ms: u32) {
        // A character this young can't have lost minutes to a crash.
        let max_lost = if igt_ms <= NEW_CHARACTER_MS {
            NEW_CHARACTER_MS / 2
        } else {
            MAX_LOST_MS
        };
        let closest = self
            .known
            .iter()
            .enumerate()
            .filter(|(_, known)| {
                igt_ms <= known.igt_ms.saturating_add(MAX_GAINED_MS)
                    && igt_ms.saturating_add(max_lost) >= known.igt_ms
            })
            .min_by_key(|(_, known)| known.igt_ms.abs_diff(igt_ms))
            .map(|(index, _)| index);

        let expected = closest.map(|index| self.known[index].checks.clone());
        self.settling = Some((now, expected.unwrap_or_default()));
        self.current = match closest {
            Some(index) => Current::Ours(index),
            None if igt_ms <= NEW_CHARACTER_MS => {
                self.known.push(Known {
                    key: new_key(),
                    igt_ms,
                    checks: BTreeSet::new(),
                });
                self.save(now);
                Current::Ours(self.known.len() - 1)
            }
            None => Current::Unknown {
                key: new_key(),
                igt_ms,
                checks: BTreeSet::new(),
            },
        };
    }

    /// Call after observe_time, whenever the finished checks have been read.
    /// `all_read` is false while some of them can't be read yet.
    pub fn observe_checks(&mut self, now: Instant, done: &[i32], all_read: bool) {
        if let Some((loaded_at, expected)) = &self.settling {
            // Finishing one check right as you quit is possible; several aren't.
            let surprises = done.iter().filter(|flag| !expected.contains(flag)).count();
            if surprises > 1
                && let Current::Ours(index) = self.current
            {
                // The time fits, but the checks don't: another character.
                let igt_ms = self.known[index].igt_ms;
                self.current = Current::Unknown {
                    key: new_key(),
                    igt_ms,
                    checks: BTreeSet::new(),
                };
            }
            if !all_read && now.duration_since(*loaded_at) < SETTLE_TIME {
                return;
            }
            self.settling = None;
        }
        match &mut self.current {
            Current::Nobody => {}
            Current::Ours(index) => {
                let known = &mut self.known[*index].checks;
                let before = known.len();
                known.extend(done);
                if known.len() != before {
                    self.save(now);
                }
            }
            Current::Unknown { checks, .. } => checks.extend(done),
        }
    }

    /// The website recognised the character we called `sent`, and knows it as
    /// `answered`: remember it from now on.
    pub fn accepted(&mut self, now: Instant, sent: &str, answered: Option<&str>) {
        let Current::Unknown {
            key,
            igt_ms,
            checks,
        } = &self.current
        else {
            return;
        };
        if key != sent {
            return; // an answer about a character that was loaded before
        }
        let character = Known {
            key: answered.unwrap_or(sent).to_string(),
            igt_ms: *igt_ms,
            checks: checks.clone(),
        };
        self.known.retain(|known| known.key != character.key);
        self.known.push(character);
        self.current = Current::Ours(self.known.len() - 1);
        self.save(now);
    }

    /// The loaded character's name and whether it's one of ours. None on
    /// menus, and for a moment after a load while we're still making sure.
    pub fn loaded(&self) -> Option<(&str, bool)> {
        if self.settling.is_some() {
            return None;
        }
        match &self.current {
            Current::Nobody => None,
            Current::Ours(index) => Some((&self.known[*index].key, true)),
            Current::Unknown { key, .. } => Some((key, false)),
        }
    }

    /// Whether the loaded character is one of ours, going by its time alone
    /// while we're still making sure.
    pub fn is_ours(&self) -> bool {
        matches!(self.current, Current::Ours(_))
    }
}

/// "<key> <igt> <check>,<check>,...", or None if the line is damaged.
fn parse_character(line: &str) -> Option<Known> {
    let mut parts = line.split(' ');
    let key = parts.next()?.to_string();
    if key.len() != 16 || !key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let igt_ms = parts.next()?.parse().ok()?;
    let checks = parts
        .next()
        .unwrap_or_default()
        .split(',')
        .filter_map(|flag| flag.trim().parse().ok())
        .collect();
    Some(Known {
        key,
        igt_ms,
        checks,
    })
}

/// 16 random hex digits. (RandomState is seeded randomly by the standard library.)
fn new_key() -> String {
    format!("{:016x}", RandomState::new().build_hasher().finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: u32 = 60_000;
    const HOUR: u32 = 60 * MINUTE;

    fn fresh() -> RunCharacters {
        RunCharacters::from_text("", "seed-1")
    }

    /// Loads a character (after a main menu) and returns (name, ours).
    fn load(run: &mut RunCharacters, igt: u32, done: &[i32]) -> (String, bool) {
        let now = Instant::now();
        run.observe_time(now, None);
        assert!(run.observe_time(now, Some(igt)));
        run.observe_checks(now, done, true);
        let (key, ours) = run.loaded().expect("settled");
        (key.to_string(), ours)
    }

    fn play(run: &mut RunCharacters, igt: u32, done: &[i32]) {
        let now = Instant::now();
        assert!(!run.observe_time(now, Some(igt)));
        run.observe_checks(now, done, true);
    }

    #[test]
    fn an_old_character_is_not_ours() {
        let mut run = fresh();
        assert!(!load(&mut run, 5 * HOUR, &[1, 2, 3]).1);
        assert!(!run.is_ours());
    }

    #[test]
    fn a_new_character_is_ours_through_quit_outs_and_crashes() {
        let mut run = fresh();
        let (key, ours) = load(&mut run, 4_000, &[]);
        assert!(ours);
        play(&mut run, HOUR, &[1, 2, 3]);
        assert_eq!(
            load(&mut run, HOUR - 1_500, &[1, 2, 3]),
            (key.clone(), true)
        );
        play(&mut run, 2 * HOUR, &[1, 2, 3, 4]);
        // A crash: back to an older save, with one check lost.
        assert_eq!(
            load(&mut run, 2 * HOUR - 4 * MINUTE, &[1, 2, 3]),
            (key, true)
        );
    }

    #[test]
    fn an_old_character_in_the_middle_of_a_run() {
        let mut run = fresh();
        let (key, _) = load(&mut run, 4_000, &[]);
        play(&mut run, HOUR, &[1, 2, 3]);
        assert!(!load(&mut run, 5 * HOUR, &[1, 2, 3, 4, 5]).1); // further along
        assert!(!load(&mut run, 20 * MINUTE, &[]).1); // not as far
        assert!(!load(&mut run, HOUR - MINUTE, &[7, 8, 9]).1); // the time fits, the checks don't
        assert_eq!(load(&mut run, HOUR - 1_000, &[1, 2, 3]), (key, true)); // and back
    }

    #[test]
    fn a_second_character_gets_its_own_name() {
        let mut run = fresh();
        let (first, _) = load(&mut run, 4_000, &[]);
        play(&mut run, HOUR, &[1, 2]);
        let (second, ours) = load(&mut run, 4_000, &[]);
        assert!(ours && second != first);
        play(&mut run, 10 * MINUTE, &[9]);
        assert_eq!(load(&mut run, HOUR - 1_000, &[1, 2]), (first, true));
        assert_eq!(load(&mut run, 10 * MINUTE - 1_000, &[9]), (second, true));
    }

    #[test]
    fn nothing_is_named_until_the_checks_are_read() {
        let mut run = fresh();
        load(&mut run, 4_000, &[]);
        play(&mut run, HOUR, &[1, 2]);
        let start = Instant::now();
        run.observe_time(start, None);
        run.observe_time(start, Some(HOUR));
        run.observe_checks(start, &[], false);
        assert!(run.loaded().is_none());
        assert!(run.is_ours()); // going by the time
        run.observe_checks(start + SETTLE_TIME, &[1], false); // long enough
        assert_eq!(run.loaded().map(|(_, ours)| ours), Some(true));
    }

    #[test]
    fn checks_that_show_up_late_still_give_it_away() {
        let mut run = fresh();
        load(&mut run, 4_000, &[]);
        play(&mut run, HOUR, &[1, 2]);
        let now = Instant::now();
        run.observe_time(now, None);
        run.observe_time(now, Some(HOUR));
        run.observe_checks(now, &[], false);
        run.observe_checks(now, &[7, 8, 9], true);
        assert_eq!(run.loaded().map(|(_, ours)| ours), Some(false));
    }

    #[test]
    fn the_website_can_recognise_a_character() {
        let mut run = fresh();
        let (sent, ours) = load(&mut run, 2 * HOUR, &[1, 2]);
        assert!(!ours);
        run.accepted(Instant::now(), "someone else", Some("aaaaaaaaaaaaaaaa"));
        assert!(!run.is_ours());
        run.accepted(Instant::now(), &sent, Some("00000000000000ff"));
        assert_eq!(run.loaded(), Some(("00000000000000ff", true)));
        assert_eq!(
            load(&mut run, 2 * HOUR, &[1, 2]),
            ("00000000000000ff".to_string(), true)
        );
    }

    #[test]
    fn the_list_survives_a_restart() {
        let mut run = fresh();
        let (key, _) = load(&mut run, 4_000, &[]);
        play(&mut run, HOUR, &[5, 6]);
        let text = run.to_text();
        let mut again = RunCharacters::from_text(&text, "seed-1");
        assert_eq!(load(&mut again, HOUR - 1_000, &[5, 6]), (key.clone(), true));
        // Another seed's list doesn't count here.
        assert!(
            !load(
                &mut RunCharacters::from_text(&text, "seed-2"),
                HOUR,
                &[5, 6]
            )
            .1
        );
        // Offline and back online on the same seed.
        let offline = RunCharacters::from_text(&text, "").to_text();
        assert_eq!(offline, text);
        let started_offline = text.replace("seed seed-1", "seed ");
        let mut online = RunCharacters::from_text(&started_offline, "seed-1");
        assert_eq!(load(&mut online, HOUR, &[5, 6]), (key, true));
        assert!(online.to_text().starts_with("seed seed-1\n"));
    }

    #[test]
    fn damaged_lines_are_skipped() {
        let run = RunCharacters::from_text("seed s\ncharacter\ncharacter zz 1 2\nrubbish\n", "s");
        assert!(run.known.is_empty());
    }
}
