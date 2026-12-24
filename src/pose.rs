//! Where and how a drawing is shown: place, direction and bend of the body.

use windows_numerics::Matrix3x2;

use crate::debris::Bone;
use crate::sprite::Art;
use crate::swim::Swim;
use crate::tank::Fish;

/// Where the mouth is in the shark drawing, as a share of its width and height.
const MOUTH: [f32; 2] = [0.855, 0.67];
/// How far a tail sways, as a share of the length of the body.
const SWAY: f32 = 0.046;

pub struct Pose {
    pub art: Art,
    /// The point on the screen where `pivot` sits.
    at: [f32; 2],
    /// The point the drawing hangs on, as a share of its width and height.
    pivot: [f32; 2],
    /// 1 is as drawn, -1 is mirrored, 0 is seen edge on. Left to right, then top to bottom.
    flip: [f32; 2],
    /// Direction in radians. Positive turns the nose of an unmirrored drawing down.
    angle: f32,
    /// 1 is full size.
    zoom: f32,
    /// Position in the tail beat, in radians.
    beat: f32,
    /// How strongly the body bends, from 0 to 1.
    effort: f32,
    /// How full the belly is, from 0 to 1.
    belly: f32,
}

impl Pose {
    /// The shark hangs on its mouth and points where it swims. It rolls over to stay upright.
    /// `jaw` is how far the mouth is open, `stretch` how much longer the body is,
    /// `belly` how full it is.
    pub fn shark(swim: &Swim, jaw: usize, stretch: f32, belly: f32) -> Self {
        Self {
            art: Art::Shark(jaw),
            at: swim.mouth,
            pivot: MOUTH,
            flip: [1.0 + stretch, swim.roll * (1.0 - stretch)],
            angle: swim.angle,
            zoom: 1.0,
            beat: swim.beat,
            effort: 0.35 + 0.65 * swim.effort(),
            belly,
        }
    }

    /// A fish turns around on the spot and only tilts a little.
    pub fn fish(fish: &Fish) -> Self {
        Self {
            art: Art::Fish(fish.kind, fish.coat, fish.shape()),
            at: fish.at,
            pivot: [0.5, 0.5],
            flip: [fish.turn, 1.0],
            angle: fish.tilt * fish.turn + fish.spin,
            zoom: 1.0,
            beat: fish.beat,
            effort: 0.6,
            belly: 0.0,
        }
    }

    pub fn bone(bone: &Bone) -> Self {
        Self {
            art: Art::Bone(bone.kind),
            at: bone.at,
            pivot: [0.5, 0.5],
            flip: [1.0, 1.0],
            angle: bone.angle,
            zoom: bone.zoom(),
            beat: 0.0,
            effort: 0.0,
            belly: 0.0,
        }
    }

    /// Moves a drawing of this size to its place on the screen.
    pub fn matrix(&self, [width, height]: [f32; 2], scale: f32) -> Matrix3x2 {
        let scale = scale * self.zoom;
        Matrix3x2::translation(-width * self.pivot[0], -height * self.pivot[1])
            * Matrix3x2 {
                m11: scale * self.flip[0],
                m22: scale * self.flip[1],
                ..Default::default()
            }
            * Matrix3x2::rotation(self.angle.to_degrees())
            * Matrix3x2::translation(self.at[0], self.at[1])
    }

    /// How much higher and lower a column reaches because of the belly, as a share of the
    /// height. It hangs down more than it sticks up.
    pub fn bulge(&self, column: f32, width: f32) -> [f32; 2] {
        let away = (column / width - 0.52) / 0.17;
        let round = self.belly * (-away * away).exp();
        [0.10 * round, 0.30 * round]
    }

    /// How far down a column of the drawing moves, in pixels of the drawing.
    pub fn bend(&self, column: f32, width: f32) -> f32 {
        let along = column / width;
        let loose = (1.0 - along).powi(2);
        loose * (self.beat + along * 3.5).sin() * self.effort * width * SWAY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHARK: [f32; 2] = [65.0, 36.0];

    /// Where a point of the drawing lands on the screen.
    fn land(pose: &Pose, size: [f32; 2], [x, y]: [f32; 2]) -> [f32; 2] {
        let m = pose.matrix(size, 5.0);
        [x * m.m11 + y * m.m21 + m.m31, x * m.m12 + y * m.m22 + m.m32]
    }

    fn swim_to(start: [f32; 2], target: [f32; 2]) -> Swim {
        let mut swim = Swim::new(start);
        for _ in 0..130 {
            swim.step(target, 1.0 / 260.0);
        }
        swim
    }

    #[test]
    fn body_trails_behind_the_mouth_with_the_fin_up() {
        let [tail, fin] = [[0.0, 20.0], [30.0, 0.0]];
        for (target, tail_side) in [([4000.0, 500.0], -1.0), ([-4000.0, 500.0], 1.0)] {
            let swim = swim_to([500.0, 500.0], target);
            let pose = Pose::shark(&swim, 0, 0.0, 0.0);
            let across = land(&pose, SHARK, tail)[0] - swim.mouth[0];
            assert!(
                across * tail_side > 200.0,
                "tail is {across} from the mouth"
            );
            assert!(land(&pose, SHARK, fin)[1] < swim.mouth[1], "the fin is up");
        }
    }

    #[test]
    fn nose_points_down_when_diving() {
        let swim = swim_to([500.0, 0.0], [500.0, 4000.0]);
        let tail = land(&Pose::shark(&swim, 0, 0.0, 0.0), SHARK, [0.0, 20.0]);
        assert!(tail[1] < swim.mouth[1] - 200.0);
    }

    #[test]
    fn fish_face_where_they_go_and_tilt_the_right_way() {
        for turn in [1.0, -1.0] {
            let pose = Pose {
                art: Art::Shark(0),
                at: [1000.0, 500.0],
                pivot: [0.5, 0.5],
                flip: [turn, 1.0],
                angle: 0.3 * turn,
                zoom: 1.0,
                beat: 0.0,
                effort: 0.6,
                belly: 0.0,
            };
            let size = [40.0, 20.0];
            let nose = land(&pose, size, [40.0, 10.0]);
            assert!((nose[0] - 1000.0) * turn > 80.0, "faces {turn}");
            assert!(nose[1] > 520.0, "the nose is down");
            assert!(land(&pose, size, [20.0, 0.0])[1] < 500.0, "the back is up");
        }
    }

    #[test]
    fn nose_is_still_and_tail_sways() {
        let mut swim = Swim::new([0.0, 0.0]);
        let mut widest = 0.0f32;
        for _ in 0..500 {
            swim.step([5000.0, 0.0], 1.0 / 260.0);
            let pose = Pose::shark(&swim, 0, 0.0, 0.0);
            assert!(pose.bend(65.0, 65.0).abs() < 0.001);
            widest = widest.max(pose.bend(0.0, 65.0).abs());
        }
        assert!(widest > 1.5 && widest <= 3.0, "{widest}");
    }
}
