//! Turns uneven frame times into even motion.

use std::time::Instant;

/// The longest step, in seconds. After a pause the game goes on instead of leaping.
const LONGEST: f32 = 0.1;

/// Follows how often Windows really asks for frames. That is not always the refresh rate:
/// with two different screens, the slower one can be asked at the rate of the faster one.
pub struct Pace {
    last: Instant,
    /// The usual time between two frames, in seconds.
    usual: f32,
    /// Time that passed but was not shown yet, in seconds.
    owed: f32,
    /// The time since the frame before, however long it was.
    paused: f32,
}

impl Pace {
    /// `guess` is the expected time between frames, used until real ones are known.
    pub fn new(guess: f32) -> Self {
        Self {
            last: Instant::now(),
            usual: guess,
            owed: 0.0,
            paused: 0.0,
        }
    }

    /// How much time the next frame moves on, in seconds.
    pub fn next(&mut self) -> f32 {
        let now = Instant::now();
        let elapsed = (now - self.last).as_secs_f32();
        self.last = now;
        self.paused = elapsed;
        self.even_out(elapsed)
    }

    /// Did the game stand still, for example because the PC slept?
    pub fn was_paused(&self) -> bool {
        self.paused > 1.0
    }

    /// The clock wobbles a little from frame to frame, which the eye sees as jitter.
    /// Small differences are averaged away; missed frames count in full.
    fn even_out(&mut self, elapsed: f32) -> f32 {
        if elapsed > self.usual * 1.5 {
            // Follow a real change to slower frames, but only over many of them.
            self.usual += (elapsed.min(LONGEST) - self.usual) * 0.02;
            return elapsed.min(LONGEST);
        }
        self.usual += (elapsed - self.usual) * 0.1;
        // Pay back a little at a time, so motion never drifts from the clock.
        let step = self.usual + self.owed * 0.05;
        self.owed += elapsed - step;
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays frames and returns the time shown and the time that really passed.
    fn play(guess: f32, frames: impl Iterator<Item = f32>) -> (f32, f32) {
        let mut pace = Pace::new(guess);
        frames.fold((0.0, 0.0), |(shown, real), elapsed| {
            (shown + pace.even_out(elapsed), real + elapsed)
        })
    }

    #[test]
    fn speed_is_right_when_frames_come_faster_than_the_screen() {
        let (shown, real) = play(1.0 / 165.0, (0..260).map(|_| 1.0 / 260.0));
        assert!((shown / real - 1.0).abs() < 0.03, "{shown} of {real}");
    }

    #[test]
    fn speed_is_right_when_frames_come_slower() {
        let (shown, real) = play(1.0 / 260.0, (0..60).map(|_| 1.0 / 60.0));
        assert!((shown / real - 1.0).abs() < 0.03, "{shown} of {real}");
    }

    #[test]
    fn wobble_is_smoothed_and_a_missed_frame_counts() {
        let mut pace = Pace::new(0.004);
        for frame in 0..100 {
            let wobble = if frame % 2 == 0 { 0.0004 } else { -0.0004 };
            let step = pace.even_out(0.004 + wobble);
            assert!((step - 0.004).abs() < 0.00005, "{step}");
        }
        assert_eq!(pace.even_out(0.008), 0.008);
        assert_eq!(pace.even_out(20.0), LONGEST);
    }
}
