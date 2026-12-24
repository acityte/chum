//! What a meal leaves behind: crumbs, bubbles and bones. Pure math.

use crate::sprite::Kind;
use crate::tank::Random;

/// More than this is never on the screen.
const MOST: usize = 500;

/// A small square.
pub struct Speck {
    pub at: [f32; 2],
    velocity: [f32; 2],
    /// Speed it gains downwards per second. Bubbles rise.
    weight: f32,
    age: f32,
    life: f32,
    /// Side in screen pixels.
    pub side: f32,
    pub color: [f32; 3],
}

impl Speck {
    /// From 1 to 0. It fades at the end of its life.
    pub fn opacity(&self) -> f32 {
        ((1.0 - self.age / self.life) * 3.0).clamp(0.0, 1.0)
    }
}

/// What is left of a fish.
pub struct Bone {
    pub kind: Kind,
    pub at: [f32; 2],
    velocity: [f32; 2],
    pub angle: f32,
    spin: f32,
    age: f32,
}

impl Bone {
    /// Big ones stay longer.
    fn life(&self) -> f32 {
        1.6 + 1.6 * self.kind.heft()
    }

    /// It gets small at the end of its life.
    pub fn zoom(&self) -> f32 {
        ((self.life() - self.age) / 0.25).clamp(0.0, 1.0)
    }
}

pub struct Debris {
    pub specks: Vec<Speck>,
    pub bones: Vec<Bone>,
    /// Screen pixels per pixel of a drawing.
    scale: f32,
    random: Random,
}

impl Debris {
    pub fn new(scale: f32, seed: u64) -> Self {
        Self {
            specks: Vec::new(),
            bones: Vec::new(),
            scale,
            random: Random::new(seed),
        }
    }

    /// Between -1 and 1.
    fn any(&mut self) -> f32 {
        self.random.share() * 2.0 - 1.0
    }

    /// Pieces of a fish fly out of the mouth. `ahead` is the direction of the shark.
    pub fn crumbs(&mut self, at: [f32; 2], ahead: [f32; 2], colors: &[[f32; 3]], heft: f32) {
        for index in 0..9 + (heft * 55.0) as usize {
            let speed = self.scale * (30.0 + (55.0 + 70.0 * heft) * self.random.share());
            let [x, y] = [self.any(), self.any()];
            // A whale loses chunks.
            let side = self.scale * (1.0 + self.random.share() * (0.8 + 3.2 * heft)).floor();
            let life = 0.45 + 0.4 * self.random.share();
            self.add(Speck {
                at: [at[0] + x * self.scale * 4.0, at[1] + y * self.scale * 4.0],
                velocity: [
                    (ahead[0] * 0.5 + x) * speed,
                    (ahead[1] * 0.5 + y - 0.5) * speed,
                ],
                weight: self.scale * 170.0,
                age: 0.0,
                life,
                side,
                color: colors[index % colors.len()],
            });
        }
    }

    pub fn bubbles(&mut self, at: [f32; 2], count: usize) {
        for _ in 0..count {
            let [x, y] = [self.any(), self.any()];
            let side = self.scale * if self.random.share() < 0.4 { 2.0 } else { 1.0 };
            let life = 0.7 + 0.6 * self.random.share();
            self.add(Speck {
                at: [at[0] + x * self.scale * 5.0, at[1] + y * self.scale * 3.0],
                velocity: [x * self.scale * 12.0, -self.scale * 12.0],
                weight: -self.scale * 40.0,
                age: 0.0,
                life,
                side,
                color: [0.72, 0.89, 0.97],
            });
        }
    }

    pub fn bone(&mut self, at: [f32; 2], ahead: [f32; 2], kind: Kind) {
        // Heavy ones hardly turn.
        let light = 1.0 - 0.85 * kind.heft();
        let spin = self.any();
        self.bones.push(Bone {
            kind,
            at,
            velocity: [ahead[0] * self.scale * 45.0, -self.scale * 22.0],
            angle: 0.0,
            spin: (spin + 1.5 * spin.signum()) * light,
            age: 0.0,
        });
    }

    fn add(&mut self, speck: Speck) {
        if self.specks.len() < MOST {
            self.specks.push(speck);
        }
    }

    pub fn step(&mut self, seconds: f32) {
        for speck in &mut self.specks {
            speck.age += seconds;
            speck.velocity[1] += speck.weight * seconds;
            // Water slows everything down.
            let drag = (-2.5 * seconds).exp();
            for axis in 0..2 {
                speck.velocity[axis] *= drag;
                speck.at[axis] += speck.velocity[axis] * seconds;
            }
        }
        self.specks.retain(|speck| speck.age < speck.life);
        for bone in &mut self.bones {
            bone.age += seconds;
            bone.velocity[0] *= (-2.0 * seconds).exp();
            bone.velocity[1] += self.scale * 55.0 * seconds;
            bone.angle += bone.spin * seconds;
            for axis in 0..2 {
                bone.at[axis] += bone.velocity[axis] * seconds;
            }
        }
        self.bones.retain(|bone| bone.age < bone.life());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_moves_and_then_goes_away() {
        let mut debris = Debris::new(5.0, 3);
        debris.crumbs([100.0, 100.0], [1.0, 0.0], &[[1.0, 0.0, 0.0]], 0.0);
        let crumbs = debris.specks.len();
        debris.bubbles([100.0, 100.0], 10);
        debris.bone([100.0, 100.0], [1.0, 0.0], Kind::Minnow);
        for _ in 0..30 {
            debris.step(0.01);
        }
        assert_eq!(debris.specks.len(), crumbs + 10);
        assert!(debris.bones[0].at[0] > 100.0);
        assert!(debris.specks.iter().all(|speck| speck.opacity() > 0.0));
        for _ in 0..200 {
            debris.step(0.01);
        }
        assert!(debris.specks.is_empty() && debris.bones.is_empty());
    }

    #[test]
    fn there_is_a_limit() {
        let mut debris = Debris::new(5.0, 3);
        for _ in 0..100 {
            debris.bubbles([0.0, 0.0], 50);
        }
        assert_eq!(debris.specks.len(), MOST);
    }
}
