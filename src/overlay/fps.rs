//! The FPS counter: how many frames the game showed in the last half second.
//! Off unless the player turns it on (website Settings, or `[hud] show_fps`).

use std::time::{Duration, Instant};

/// A new number this often. Every frame would flicker too fast to read.
const UPDATE_EVERY: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct FpsCounter {
    /// When this count started, and the frames since then.
    counting: Option<(Instant, u32)>,
    shown: Option<u32>,
}

impl FpsCounter {
    /// Call once per frame. Gives the number to show (None for the first half second).
    pub fn frame(&mut self, now: Instant) -> Option<u32> {
        let Some((since, frames)) = &mut self.counting else {
            self.counting = Some((now, 0));
            return self.shown;
        };
        *frames += 1;
        let elapsed = now.duration_since(*since);
        if elapsed >= UPDATE_EVERY {
            self.shown = Some((*frames as f32 / elapsed.as_secs_f32()).round() as u32);
            self.counting = Some((now, 0));
        }
        self.shown
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::FpsCounter;

    /// Runs the counter for two seconds at a steady speed.
    fn at(fps: u32) -> Option<u32> {
        let start = Instant::now();
        let mut counter = FpsCounter::default();
        (0..=fps * 2)
            .map(|frame| counter.frame(start + Duration::from_secs(1) * frame / fps))
            .last()
            .flatten()
    }

    #[test]
    fn counts_frames_per_second() {
        assert_eq!(at(60), Some(60));
        assert_eq!(at(30), Some(30));
        assert_eq!(at(144), Some(144));
    }

    #[test]
    fn shows_nothing_until_it_knows() {
        let mut counter = FpsCounter::default();
        let start = Instant::now();
        assert_eq!(counter.frame(start), None);
        assert_eq!(counter.frame(start + Duration::from_millis(16)), None);
    }
}
