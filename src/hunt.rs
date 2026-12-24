//! The bite as the player sees it: lunge, snap, chew, then gulp or spit.
//! Pure timing: no window, no clock, so tests can run it.

use std::f32::consts::{PI, TAU};

/// The mouth needs this long to open, and may stay open this long to reach a fish.
const OPENING: f32 = 0.08;
const LUNGE: f32 = 0.36;
/// Everything stands still for a moment when the teeth hit. That is what makes it feel hard.
const FREEZE: f32 = 0.05;
const SNAP: f32 = 0.11;
const REOPEN: f32 = 0.09;
/// Chew at least this long, and give up after a while without an answer.
const CHEW: f32 = 0.35;
const GIVE_UP: f32 = 8.0;
const GULP: f32 = 0.3;
const SPIT: f32 = 0.28;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Rest,
    Lunge,
    Snap,
    Reopen,
    Chew,
    Gulp,
    Spit,
}

/// What the game has to do now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cue {
    /// The mouth is open: is there a fish in it?
    Reach,
    /// The teeth met in the water.
    Miss,
    /// The teeth went through the fish again.
    Bite,
    /// The teeth meet while it chews.
    Chew,
    /// All swallowed. Gulp or spit, if it is known which.
    Decide,
    /// No answer came.
    GiveUp,
}

pub struct Hunt {
    phase: Phase,
    time: f32,
    /// Bites done and bites needed. Both are 0 without a fish.
    done: u8,
    needed: u8,
}

impl Hunt {
    pub fn new() -> Self {
        Self {
            phase: Phase::Rest,
            time: 0.0,
            done: 0,
            needed: 0,
        }
    }

    fn go(&mut self, phase: Phase) {
        self.phase = phase;
        self.time = 0.0;
    }

    /// The player clicked. Nothing happens with a full mouth. Says if it starts.
    pub fn lunge(&mut self) -> bool {
        let rests = self.phase == Phase::Rest;
        if rests {
            [self.done, self.needed] = [0, 0];
            self.go(Phase::Lunge);
        }
        rests
    }

    /// There is a fish in the mouth, and it takes this many bites.
    pub fn bite(&mut self, needed: u8) {
        [self.done, self.needed] = [1, needed];
        self.go(Phase::Snap);
    }

    pub fn gulp(&mut self) {
        self.go(Phase::Gulp);
    }

    pub fn spit(&mut self) {
        self.go(Phase::Spit);
    }

    pub fn step(&mut self, seconds: f32) -> Option<Cue> {
        let jaw = self.jaw();
        self.time += seconds;
        match self.phase {
            Phase::Rest => {}
            Phase::Lunge if self.time > LUNGE => {
                self.go(Phase::Snap);
                return Some(Cue::Miss);
            }
            Phase::Lunge if self.time > OPENING => return Some(Cue::Reach),
            Phase::Lunge => {}
            Phase::Snap if self.time > SNAP => self.go(if self.needed == 0 {
                Phase::Rest
            } else if self.done < self.needed {
                Phase::Reopen
            } else {
                Phase::Chew
            }),
            Phase::Snap => {}
            Phase::Reopen if self.time > REOPEN => {
                self.done += 1;
                self.go(Phase::Snap);
                return Some(Cue::Bite);
            }
            Phase::Reopen => {}
            Phase::Chew if jaw > self.jaw() => return Some(Cue::Chew),
            Phase::Chew if self.time > GIVE_UP => return Some(Cue::GiveUp),
            Phase::Chew if self.time > CHEW => return Some(Cue::Decide),
            Phase::Chew => {}
            Phase::Gulp if self.time > GULP => self.go(Phase::Rest),
            Phase::Spit if self.time > SPIT => self.go(Phase::Rest),
            Phase::Gulp | Phase::Spit => {}
        }
        None
    }

    /// How far the mouth is open, from 0 (closed) to 3.
    pub fn jaw(&self) -> usize {
        let opening = |length: f32| 1 + (self.time / length * 3.0).min(2.0) as usize;
        match self.phase {
            Phase::Rest | Phase::Snap | Phase::Gulp => 0,
            Phase::Lunge => opening(OPENING),
            Phase::Reopen => opening(REOPEN),
            Phase::Chew => (self.time * 9.0) as usize % 2,
            Phase::Spit if self.time < SPIT * 0.7 => 3,
            Phase::Spit => 1,
        }
    }

    /// How fast time passes for the shark.
    pub fn tempo(&self) -> f32 {
        match self.phase {
            Phase::Lunge => 2.4,
            Phase::Snap if self.needed > 0 && self.time < FREEZE => 0.0,
            _ => 1.0,
        }
    }

    pub fn is_lunging(&self) -> bool {
        self.phase == Phase::Lunge
    }

    /// How much longer (and thinner) the body is than normal, as a share.
    pub fn stretch(&self) -> f32 {
        match self.phase {
            Phase::Lunge => 0.10 * (self.time / OPENING).min(1.0),
            Phase::Snap => -0.10 * (1.0 - self.time / SNAP),
            Phase::Chew => -0.02 * (self.time * 9.0 * PI).sin().abs(),
            // Something big goes down.
            Phase::Gulp => -0.13 * (self.time / GULP * PI).sin(),
            Phase::Spit => 0.08 * (self.time / SPIT * TAU).sin(),
            _ => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 260.0;

    /// Runs until this cue or too long, and says how long it took.
    fn until(hunt: &mut Hunt, cue: Cue) -> f32 {
        for frame in 0..4000 {
            if hunt.step(FRAME) == Some(cue) {
                return frame as f32 * FRAME;
            }
        }
        panic!("{cue:?} never came");
    }

    #[test]
    fn a_click_into_the_water_only_snaps() {
        let mut hunt = Hunt::new();
        hunt.lunge();
        until(&mut hunt, Cue::Reach);
        assert_eq!(hunt.jaw(), 3);
        for _ in 0..200 {
            assert!(matches!(
                hunt.step(FRAME),
                None | Some(Cue::Reach | Cue::Miss)
            ));
        }
        assert_eq!(hunt.phase, Phase::Rest);
        assert_eq!(hunt.jaw(), 0);
    }

    #[test]
    fn a_big_fish_takes_more_bites() {
        for needed in 1..=4 {
            let mut hunt = Hunt::new();
            hunt.lunge();
            until(&mut hunt, Cue::Reach);
            hunt.bite(needed);
            assert_eq!(hunt.tempo(), 0.0, "stands still when the teeth hit");
            for _ in 1..needed {
                until(&mut hunt, Cue::Bite);
            }
            let chewed = until(&mut hunt, Cue::Decide);
            assert!(chewed < 0.6, "{chewed}");
            assert_eq!(hunt.done, needed);
        }
    }

    #[test]
    fn a_full_mouth_ignores_clicks() {
        let mut hunt = Hunt::new();
        hunt.lunge();
        hunt.bite(1);
        until(&mut hunt, Cue::Decide);
        hunt.lunge();
        assert_eq!(hunt.phase, Phase::Chew);
        until(&mut hunt, Cue::GiveUp);
        hunt.spit();
        assert_eq!(hunt.jaw(), 3);
    }

    #[test]
    fn the_body_is_normal_at_rest() {
        let mut hunt = Hunt::new();
        assert_eq!(hunt.stretch(), 0.0);
        hunt.lunge();
        for _ in 0..500 {
            hunt.step(FRAME);
            assert!(hunt.stretch().abs() <= 0.13);
        }
        assert_eq!(hunt.stretch(), 0.0);
    }
}
