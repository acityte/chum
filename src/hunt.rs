//! The bite as the player sees it: lunge, snap, chew, then gulp or spit.
//! Pure timing: no window, no clock, so tests can run it.

use std::f32::consts::{PI, TAU};

/// The mouth needs this long to open, and may stay open this long to reach a fish.
const OPENING: f32 = 0.08;
const LUNGE: f32 = 0.36;
/// Times for the smallest and the biggest fish. A whale is work.
/// Everything stands still for a moment when the teeth hit. That is what makes it feel hard.
const FREEZE: [f32; 2] = [0.025, 0.10];
const SNAP: [f32; 2] = [0.08, 0.19];
const REOPEN: [f32; 2] = [0.07, 0.15];
const CHEW: [f32; 2] = [0.12, 0.70];
const GULP: [f32; 2] = [0.18, 0.60];
/// Give up after a while without an answer.
const GIVE_UP: f32 = 8.0;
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
    /// How big the fish is, from 0 to 1.
    heft: f32,
}

impl Hunt {
    pub fn new() -> Self {
        Self {
            phase: Phase::Rest,
            time: 0.0,
            done: 0,
            needed: 0,
            heft: 0.0,
        }
    }

    fn long(&self, [small, big]: [f32; 2]) -> f32 {
        small + (big - small) * self.heft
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
            self.heft = 0.0;
            self.go(Phase::Lunge);
        }
        rests
    }

    /// There is a fish in the mouth, and it takes this many bites.
    pub fn bite(&mut self, needed: u8, heft: f32) {
        self.heft = heft;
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
            Phase::Snap if self.time > self.long(SNAP) => self.go(if self.needed == 0 {
                Phase::Rest
            } else if self.done < self.needed {
                Phase::Reopen
            } else {
                Phase::Chew
            }),
            Phase::Snap => {}
            Phase::Reopen if self.time > self.long(REOPEN) => {
                self.done += 1;
                self.go(Phase::Snap);
                return Some(Cue::Bite);
            }
            Phase::Reopen => {}
            Phase::Chew if jaw > self.jaw() => return Some(Cue::Chew),
            Phase::Chew if self.time > GIVE_UP => return Some(Cue::GiveUp),
            Phase::Chew if self.time > self.long(CHEW) => return Some(Cue::Decide),
            Phase::Chew => {}
            Phase::Gulp if self.time > self.long(GULP) => self.go(Phase::Rest),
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
            Phase::Reopen => opening(self.long(REOPEN)),
            Phase::Chew => (self.time * self.munch()) as usize % 2,
            Phase::Spit if self.time < SPIT * 0.7 => 3,
            Phase::Spit => 1,
        }
    }

    /// How fast time passes for the shark.
    pub fn tempo(&self) -> f32 {
        match self.phase {
            Phase::Lunge => 2.4,
            Phase::Snap if self.needed > 0 && self.time < self.long(FREEZE) => 0.0,
            _ => 1.0,
        }
    }

    /// Jaw moves per second while it chews. A big mouthful goes slower.
    fn munch(&self) -> f32 {
        self.long([13.0, 6.5])
    }

    pub fn is_resting(&self) -> bool {
        self.phase == Phase::Rest
    }

    pub fn is_lunging(&self) -> bool {
        self.phase == Phase::Lunge
    }

    /// How much longer (and thinner) the body is than normal, as a share.
    pub fn stretch(&self) -> f32 {
        match self.phase {
            Phase::Lunge => 0.10 * (self.time / OPENING).min(1.0),
            Phase::Snap => -self.long([0.05, 0.14]) * (1.0 - self.time / self.long(SNAP)),
            Phase::Chew => -0.02 * (self.time * self.munch() * PI).sin().abs(),
            // Something big goes down.
            Phase::Gulp => -self.long([0.05, 0.16]) * (self.time / self.long(GULP) * PI).sin(),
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
        for needed in 1..=6 {
            let mut hunt = Hunt::new();
            hunt.lunge();
            until(&mut hunt, Cue::Reach);
            hunt.bite(needed, needed as f32 / 6.0);
            assert_eq!(hunt.tempo(), 0.0, "stands still when the teeth hit");
            for _ in 1..needed {
                until(&mut hunt, Cue::Bite);
            }
            let chewed = until(&mut hunt, Cue::Decide);
            assert!(chewed < 1.0, "{chewed}");
            assert_eq!(hunt.done, needed);
        }
    }

    #[test]
    fn a_whale_is_work_and_a_minnow_is_not() {
        let meal = |bites, heft| {
            let mut hunt = Hunt::new();
            hunt.lunge();
            hunt.bite(bites, heft);
            until(&mut hunt, Cue::Decide)
        };
        let [minnow, whale] = [meal(1, 0.0), meal(6, 1.0)];
        assert!(minnow < 0.3, "{minnow}");
        assert!((1.8..3.5).contains(&whale), "{whale}");
    }

    #[test]
    fn a_full_mouth_ignores_clicks() {
        let mut hunt = Hunt::new();
        hunt.lunge();
        hunt.bite(1, 0.0);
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
