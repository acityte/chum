//! How the shark moves. Pure math: no window, no clock, so tests can run it.

use std::f32::consts::{PI, TAU};

/// How hard the mouth chases the mouse. Higher is snappier.
const CHASE: f32 = 9.0;
/// How fast the body turns into its direction, per second.
const TURN: f32 = 10.0;
/// How fast a resting shark levels out, per second.
const LEVEL: f32 = 2.5;
/// How fast it rolls over to the other side, per second.
const ROLL: f32 = 12.0;
/// At this speed (pixels per second) it swims with full effort.
const FULL_SPEED: f32 = 1400.0;
/// Below this effort it rests: levels out instead of steering.
const RESTING: f32 = 0.04;

pub struct Swim {
    /// Where the mouth is, in pixels.
    pub mouth: [f32; 2],
    velocity: [f32; 2],
    /// Direction of the nose in radians. 0 is right, positive is down.
    pub angle: f32,
    /// 1 when it faces right, -1 when it faces left. Passes 0 while it rolls over.
    pub roll: f32,
    side: f32,
    /// Position in the tail beat, in radians.
    pub beat: f32,
}

impl Swim {
    pub fn new(mouth: [f32; 2]) -> Self {
        Self {
            mouth,
            velocity: [0.0; 2],
            angle: 0.0,
            roll: 1.0,
            side: 1.0,
            beat: 0.0,
        }
    }

    /// How hard it swims, from 0 (resting) to 1.
    pub fn effort(&self) -> f32 {
        (self.velocity[0].hypot(self.velocity[1]) / FULL_SPEED).min(1.0)
    }

    pub fn step(&mut self, target: [f32; 2], seconds: f32) {
        // A critically damped spring, solved exactly: the path is the same at any frame rate.
        let decay = (-CHASE * seconds).exp();
        for (axis, target) in target.into_iter().enumerate() {
            let gap = self.mouth[axis] - target;
            let pull = self.velocity[axis] + CHASE * gap;
            self.mouth[axis] = target + (gap + pull * seconds) * decay;
            self.velocity[axis] = (self.velocity[axis] - CHASE * pull * seconds) * decay;
        }

        let effort = self.effort();
        let (goal, rate) = if effort > RESTING {
            let rate = TURN * (effort * 4.0).min(1.0);
            (self.velocity[1].atan2(self.velocity[0]), rate)
        } else {
            (if self.side > 0.0 { 0.0 } else { PI }, LEVEL)
        };
        self.angle = wrap(self.angle + wrap(goal - self.angle) * ease(rate, seconds));

        // A margin around straight up and down, so it does not flicker between sides.
        let facing = self.angle.cos();
        if facing.abs() > 0.2 {
            self.side = facing.signum();
        }
        self.roll += (self.side - self.roll) * ease(ROLL, seconds);
        self.beat = (self.beat + (4.0 + 16.0 * effort) * seconds) % TAU;
    }

    /// How far a part of the body sways, from -1 to 1. `along` is 0 at the tail and 1 at the nose.
    pub fn sway(&self, along: f32) -> f32 {
        let loose = (1.0 - along).powi(2);
        loose * (self.beat + along * 3.5).sin() * (0.35 + 0.65 * self.effort())
    }
}

/// The share of a gap to close in this much time.
fn ease(rate: f32, seconds: f32) -> f32 {
    1.0 - (-rate * seconds).exp()
}

/// The same angle between -PI and PI.
fn wrap(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swim_to(target: [f32; 2], seconds: f32, rate: f32) -> Swim {
        let mut swim = Swim::new([100.0, 100.0]);
        for _ in 0..(seconds * rate) as usize {
            swim.step(target, 1.0 / rate);
        }
        swim
    }

    #[test]
    fn mouth_reaches_the_mouse_and_stays() {
        let swim = swim_to([900.0, 500.0], 3.0, 260.0);
        assert!((swim.mouth[0] - 900.0).abs() < 0.5);
        assert!((swim.mouth[1] - 500.0).abs() < 0.5);
        assert!(swim.effort() < 0.001);
    }

    #[test]
    fn frame_rate_does_not_change_the_path() {
        let slow = swim_to([900.0, 500.0], 0.25, 60.0);
        let fast = swim_to([900.0, 500.0], 0.25, 260.0);
        assert!((slow.mouth[0] - fast.mouth[0]).abs() < 0.5);
        assert!((slow.angle - fast.angle).abs() < 0.05);
    }

    #[test]
    fn never_swims_upside_down_at_rest() {
        let left = swim_to([-900.0, 120.0], 4.0, 260.0);
        assert!((left.roll + 1.0).abs() < 0.01, "faces left");
        assert!(left.angle.cos() < -0.99, "level");
        let right = swim_to([1900.0, 120.0], 4.0, 260.0);
        assert!((right.roll - 1.0).abs() < 0.01, "faces right");
        assert!(right.angle.cos() > 0.99, "level");
    }

    #[test]
    fn nose_is_still_and_tail_sways() {
        let mut swim = Swim::new([0.0, 0.0]);
        let mut widest = 0.0f32;
        for _ in 0..500 {
            swim.step([5000.0, 0.0], 1.0 / 260.0);
            assert!(swim.sway(1.0).abs() < 0.001);
            widest = widest.max(swim.sway(0.0).abs());
        }
        assert!(widest > 0.5 && widest <= 1.0);
    }

    #[test]
    fn a_long_pause_stays_sane() {
        let mut swim = Swim::new([0.0, 0.0]);
        swim.step([800.0, 600.0], 30.0);
        assert!(swim.mouth.iter().all(|value| value.is_finite()));
        assert!((swim.mouth[0] - 800.0).abs() < 1.0);
    }
}
