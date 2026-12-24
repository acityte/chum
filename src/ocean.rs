//! The ocean behind the game: water, light, hills, a wreck, corals and kelp.
//!
//! It is painted here, one dot per pixel of a drawing, and `stage.rs` only makes it bigger.
//! What never moves is painted once. The rest is painted over a copy of it, a few times
//! per second. The colors are soft and nothing has an outline, so the fish stand out.

use std::sync::mpsc::{Receiver, Sender, channel};

use crate::tank::Random;

type Color = [u8; 3];
/// From dark to light.
type Tones = [Color; 4];

/// Seconds between two pictures. Everything here moves slowly and in whole dots.
const PAUSE: f32 = 1.0 / 20.0;
/// Seconds until the water is all the way up or down.
const FLOOD: f32 = 1.1;
/// Height of the waves while it rises.
const WAVE: f32 = 7.0;

/// The water, from the surface down.
const WATER: [Color; 9] = [
    [78, 186, 190],
    [56, 164, 178],
    [40, 142, 164],
    [30, 121, 149],
    [24, 102, 134],
    [19, 85, 119],
    [16, 70, 104],
    [14, 58, 91],
    [12, 49, 80],
];
const FOAM: Color = [214, 243, 240];
/// Hills, from far to near: the slope and its upper edge.
const HILLS: [[Color; 2]; 3] = [
    [[20, 88, 120], [25, 99, 130]],
    [[16, 70, 102], [21, 82, 113]],
    [[12, 52, 82], [18, 66, 95]],
];
const WRECK: Tones = [[11, 44, 70], [20, 62, 86], [30, 76, 96], [44, 94, 108]];
const SAND: Tones = [
    [68, 96, 104],
    [96, 120, 116],
    [122, 142, 126],
    [152, 166, 138],
];
const ROCK: Tones = [[24, 48, 70], [38, 66, 86], [56, 86, 102], [80, 110, 118]];
const CORALS: [Tones; 5] = [
    [
        [104, 44, 74],
        [146, 62, 88],
        [184, 86, 102],
        [212, 124, 126],
    ],
    [
        [124, 70, 46],
        [166, 98, 54],
        [198, 130, 70],
        [220, 166, 100],
    ],
    [
        [74, 52, 108],
        [100, 74, 138],
        [130, 100, 164],
        [162, 134, 188],
    ],
    [
        [34, 92, 88],
        [48, 122, 108],
        [74, 152, 126],
        [116, 182, 146],
    ],
    [
        [132, 96, 48],
        [168, 132, 62],
        [198, 166, 86],
        [218, 194, 122],
    ],
];
const KELP: [Tones; 2] = [
    [[10, 58, 76], [12, 70, 82], [18, 84, 88], [28, 98, 94]],
    [[16, 66, 60], [26, 90, 66], [44, 114, 70], [76, 142, 80]],
];
const BUBBLE: Color = [150, 214, 220];
const SHADOW_FISH: Color = [17, 82, 114];

/// An old computer that sank.
const COMPUTER: &str = "
...llllllllllllllllll...
..lbbbbbbbbbbbbbbbbbbd..
..lbkkkkkkkkkkkkkkkkbd..
..lbkssssssssssssskkbd..
..lbkssssssssssssskkbd..
..lbkssswsssswssskkkbd..
..lbkssswsssswssskkkbd..
..lbkssssssssssssskkbd..
..lbkssssswwwwssskkkbd..
..lbksssswsssswsskkkbd..
..lbkssssssssssssskkbd..
..lbkkkkkkkkkkkkkkkkbd..
..lbbbbbbbbbbbbbbgbbbd..
..dddddddddddddddddddd..
......dbbbbbbbbbbd......
..lllllllllllllllllllll.
.lbbbbbbbbbbbbbkkkkkbbd.
.lbbbbbbbbbbbbbbbbbbbbd.
.dddddddddddddddddddddd.
";

/// Something that sways. It grows up from `foot`.
struct Plant {
    foot: [i32; 2],
    height: i32,
    phase: f32,
    tones: Tones,
    /// Grass has no leaves.
    leaves: bool,
}

/// A line of bubbles that rises from the ground.
struct Stream {
    foot: [i32; 2],
    phase: f32,
}

/// One picture in premultiplied BGRA. The size is in dots.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// The clock, the level of the water, and an old picture to paint over.
type Order = (f32, f32, Option<Picture>);

/// The water in front of the desktop. A thread of its own paints it, because a picture
/// takes a third of the time that a fast screen gives for a frame.
pub struct Ocean {
    orders: Sender<Order>,
    pictures: Receiver<Picture>,
    /// The picture on the screen, to paint over next.
    shown: Option<Picture>,
    is_painting: bool,
    clock: f32,
    ordered: f32,
    /// How high the water is, from 0 to 1.
    level: f32,
    /// Whether it comes or goes.
    pub rises: bool,
}

impl Ocean {
    /// `size` is the screen and `scale` the side of a dot, both in screen pixels.
    pub fn new(size: [f32; 2], scale: f32) -> Self {
        let (orders, new_orders) = channel::<Order>();
        let (done, pictures) = channel();
        // It ends when the ocean is dropped.
        std::thread::spawn(move || {
            let scenery = Scenery::new(size, scale);
            for (clock, level, old) in new_orders {
                let mut picture = old.unwrap_or_else(|| scenery.blank());
                scenery.paint(&mut picture, clock, level);
                if done.send(picture).is_err() {
                    break;
                }
            }
        });
        Self {
            orders,
            pictures,
            shown: None,
            is_painting: false,
            clock: 0.0,
            ordered: f32::MIN,
            level: 0.0,
            rises: true,
        }
    }

    /// The water ran off and nothing is left to show.
    pub fn is_dry(&self) -> bool {
        !self.rises && self.level <= 0.0
    }

    /// Returns a picture when there is a new one. Never waits for it.
    pub fn step(&mut self, seconds: f32) -> Option<&Picture> {
        self.clock += seconds;
        let before = self.level;
        let way = if self.rises { seconds } else { -seconds };
        self.level = (before + way / FLOOD).clamp(0.0, 1.0);
        let new = self.pictures.try_recv().ok();
        let is_new = new.is_some();
        let mut old = None;
        if is_new {
            self.is_painting = false;
            old = std::mem::replace(&mut self.shown, new);
        }
        // The edge of the water is fast and needs every frame. The last one must be full.
        let is_due = self.level != before || self.clock - self.ordered >= PAUSE;
        if is_due && !self.is_painting {
            self.ordered = self.clock;
            self.is_painting = self.orders.send((self.clock, self.level, old)).is_ok();
        }
        self.shown.as_ref().filter(|_| is_new)
    }
}

/// Everything in the ocean.
struct Scenery {
    still: Canvas,
    plants: Vec<Plant>,
    streams: Vec<Stream>,
}

impl Scenery {
    fn new(size: [f32; 2], scale: f32) -> Self {
        let [width, height] = size.map(|side| (side / scale).ceil().max(1.0) as i32);
        let mut still = Canvas::new(width, height);
        // Always the same place.
        let (plants, streams) = still.build(&mut Random::new(12));
        Self {
            still,
            plants,
            streams,
        }
    }

    fn blank(&self) -> Picture {
        let [width, height] = [self.still.width, self.still.height].map(|side| side as u32);
        Picture {
            width,
            height,
            pixels: vec![0; (width * height * 4) as usize],
        }
    }

    fn paint(&self, picture: &mut Picture, time: f32, level: f32) {
        let mut canvas = self.still.clone();
        canvas.shine(time);
        canvas.school(time);
        for plant in &self.plants {
            plant.paint(&mut canvas, time);
        }
        for stream in &self.streams {
            stream.paint(&mut canvas, time);
        }

        // Slow at both ends.
        let level = level * level * (3.0 - 2.0 * level);
        let edge = (picture.height as f32 + 2.0 * WAVE + 2.0) * (1.0 - level) - WAVE - 2.0;
        let edges: Vec<i32> = (0..picture.width)
            .map(|x| {
                let x = x as f32;
                let wave = (x * 0.045 + time * 5.0).sin() + 0.5 * (x * 0.11 - time * 7.0).sin();
                (edge + wave * WAVE / 1.6).round() as i32
            })
            .collect();
        let width = picture.width as usize;
        let rows = picture.pixels.chunks_exact_mut(width * 4);
        for (y, (row, dots)) in rows.zip(canvas.dots.chunks_exact(width)).enumerate() {
            for ((pixel, dot), edge) in row.as_chunks_mut::<4>().0.iter_mut().zip(dots).zip(&edges)
            {
                let bgra = match y as i32 - edge {
                    ..0 => [0; 4],
                    0..2 => [FOAM[2], FOAM[1], FOAM[0], 255],
                    _ => [dot.color[2], dot.color[1], dot.color[0], 255],
                };
                *pixel = bgra;
            }
        }
    }
}

impl Plant {
    fn paint(&self, canvas: &mut Canvas, time: f32) {
        let [foot, ground] = self.foot;
        let [dark, low, base, light] = self.tones;
        for up in 0..self.height {
            let share = up as f32 / self.height as f32;
            let swing = (time * 0.8 + self.phase - up as f32 * 0.055).sin() * 5.5
                + (time * 0.37 + self.phase * 2.0).sin() * 3.0;
            let reach = if self.leaves { 1.0 } else { 0.45 };
            let x = foot + (swing * share.powf(1.3) * reach).round() as i32;
            let y = ground - up;
            if !self.leaves {
                canvas.dot(x, y, if share > 0.7 { light } else { base });
                continue;
            }
            canvas.dot(x, y, low);
            canvas.dot(x + 1, y, dark);
            // Leaves in turn on both sides, smaller at the top.
            let size = if share > 0.8 { 3 } else { 5 };
            for (side, start) in [(-1, 0), (1, 4)] {
                let row = (up + start) % 8;
                if up < 5 || row > 2 {
                    continue;
                }
                let color = [low, base, light][row as usize];
                let edge = if side > 0 { x + 1 } else { x };
                // They point up.
                for out in 1 + row * 2..=(size - 2 + row * 2).max(2 + row) {
                    canvas.dot(edge + side * out, y, color);
                }
            }
        }
    }
}

impl Stream {
    fn paint(&self, canvas: &mut Canvas, time: f32) {
        let way = self.foot[1] as f32;
        for number in 0..5 {
            // They come in groups, with a break.
            let start = self.phase * way + (number * (9 + number * 2)) as f32;
            let up = (time * 17.0 + start) % (way * 1.7).max(1.0);
            if up > way - 6.0 {
                continue;
            }
            let x = self.foot[0] + ((up * 0.13 + self.phase * 6.0).sin() * 2.0).round() as i32;
            let y = (way - up) as i32;
            canvas.dot(x, y, BUBBLE);
            // Every other one is big.
            if number % 2 == 0 {
                canvas.dot(x + 1, y, WATER[1]);
                canvas.dot(x, y + 1, WATER[1]);
                canvas.dot(x + 1, y + 1, WATER[2]);
            }
        }
    }
}

/// What the light does with a dot.
#[derive(Clone, Copy)]
enum Light {
    /// Beams from the surface cross it.
    Beam,
    /// Lines of light wander over it.
    Ripple,
    None,
}

#[derive(Clone, Copy)]
struct Dot {
    color: Color,
    takes: Light,
}

#[derive(Clone)]
struct Canvas {
    width: i32,
    height: i32,
    dots: Vec<Dot>,
}

/// An even pattern from 0 to 1 that mixes two colors without a visible edge.
fn pattern(x: i32, y: i32) -> f32 {
    const ORDER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    (ORDER[(y & 3) as usize][(x & 3) as usize] as f32 + 0.5) / 16.0
}

/// Height of a hill at `x`, about -1 to 1.
fn hill(x: f32, seed: f32) -> f32 {
    (x * 0.013 + seed).sin() * 0.55
        + (x * 0.031 + seed * 2.3).sin() * 0.3
        + (x * 0.083 + seed * 3.1).sin() * 0.12
        // Steps make it rock and not dunes.
        + ((x * 0.19 + seed).sin() * 2.0).round() * 0.05
}

/// What moves.
impl Canvas {
    /// Light falls in from the surface and plays on the sand.
    fn shine(&mut self, time: f32) {
        let [width, height] = [self.width, self.height];
        // Every slanted line has the same light, so it is worked out once.
        let beams: Vec<f32> = (0..width + height / 2 + 1)
            .map(|line| {
                let line = line as f32;
                let light = (line * 0.041 + time * 0.10).sin()
                    + 0.8 * (line * 0.093 - time * 0.16).sin()
                    + 0.5 * (line * 0.217 + time * 0.23).sin();
                ((light - 0.55) * 0.9).clamp(0.0, 1.0) * 2.4
            })
            .collect();
        for y in 0..height {
            let fade = (1.0 - y as f32 / (height as f32 * 0.86)).max(0.0);
            let bend = (y as f32 * 0.286 + time * 0.7).sin() * 1.6;
            for x in 0..width {
                let dot = &mut self.dots[(y * width + x) as usize];
                let step = match dot.takes {
                    Light::Beam => {
                        let light = beams[(x + y / 2) as usize] * fade;
                        (light + pattern(x, y) * 0.9 - 0.45).round().clamp(0.0, 2.0) * 9.0
                    }
                    Light::Ripple => {
                        let one = (x as f32 * 0.13 + bend).sin();
                        let two = (x as f32 * 0.09 - y as f32 * 0.31 + time * 0.5).sin();
                        if (one + two).abs() < 0.13 { 16.0 } else { 0.0 }
                    }
                    Light::None => continue,
                };
                let [r, g, b] = dot.color;
                let more = |part: u8, share: f32| part.saturating_add((step * share) as u8);
                dot.color = [more(r, 0.7), more(g, 1.15), more(b, 1.0)];
            }
        }
        // The surface from below.
        for x in 0..width {
            let across = x as f32;
            let wave = (across * 0.07 + time * 0.8).sin() + (across * 0.19 - time * 1.1).sin();
            for y in 0..=((wave * 1.3 + 1.6) / 1.1) as i32 {
                self.dot(x, y, if y == 0 { FOAM } else { [128, 214, 212] });
            }
        }
    }

    /// Small fish far away. They are only shadows, so nobody tries to eat them.
    fn school(&mut self, time: f32) {
        let way = self.width as f32 + 120.0;
        let mut random = Random::new(7);
        for _ in 0..16 {
            let [x, y, phase] = [(); 3].map(|()| random.share());
            let x = (time * 6.0 + x * 62.0) % way - 60.0 + (time * 0.7 + phase * 9.0).sin() * 3.0;
            let y = self.height as f32 * 0.36 + y * 24.0 + (time * 0.5 + phase * 6.0).sin() * 3.0;
            let [x, y] = [x.round() as i32, y.round() as i32];
            let tail = i32::from((time * 5.0 + phase * 9.0).sin() > 0.0);
            for (across, down) in [(0, 0), (1, 0), (2, 0), (3, 0), (1, 1), (2, 1), (-1, tail)] {
                self.dot(x + across, y + down, SHADOW_FISH);
            }
        }
    }
}

/// What never moves.
impl Canvas {
    fn new(width: i32, height: i32) -> Self {
        let dot = Dot {
            color: WATER[0],
            takes: Light::Beam,
        };
        Self {
            width,
            height,
            dots: vec![dot; (width * height) as usize],
        }
    }

    fn put(&mut self, x: i32, y: i32, color: Color, takes: Light) {
        if (0..self.width).contains(&x) && (0..self.height).contains(&y) {
            self.dots[(y * self.width + x) as usize] = Dot { color, takes };
        }
    }

    fn dot(&mut self, x: i32, y: i32, color: Color) {
        self.put(x, y, color, Light::None);
    }

    /// Paints from back to front. Returns what has to be painted anew every time.
    fn build(&mut self, random: &mut Random) -> (Vec<Plant>, Vec<Stream>) {
        let [width, height] = [self.width as f32, self.height as f32];
        for y in 0..self.height {
            let depth = (y as f32 / height).powf(0.8) * (WATER.len() - 1) as f32;
            // The mix is only near the border of two colors.
            let mix = (depth.fract() - 0.5) * 2.2 + 0.5;
            for x in 0..self.width {
                let tone = depth as usize + usize::from(mix > pattern(x, y));
                self.put(x, y, WATER[tone.min(WATER.len() - 1)], Light::Beam);
            }
        }
        for (layer, [slope, edge]) in HILLS.into_iter().enumerate() {
            let back = layer as f32;
            for x in 0..self.width {
                let bump = hill(x as f32 * (1.3 - back * 0.12), 1.7 + back * 2.1);
                let top = (height * (0.68 + back * 0.075 - bump * 0.09)) as i32;
                for y in top..self.height {
                    let lit = (y - top) as f32 / 9.0 + pattern(x, y) < 1.0;
                    self.put(x, y, if lit { edge } else { slope }, Light::Beam);
                }
            }
            if layer == 1 {
                self.wreck([(width * 0.70) as i32, (height * 0.845) as i32]);
            }
        }

        let ground = |x: i32| {
            let x = x as f32;
            (height * 0.885 + (x * 0.017 + 1.0).sin() * 4.0 + (x * 0.05).sin() * 1.5) as i32
        };
        let mut plants = Vec::new();
        for _ in 0..self.width / 26 {
            let x = (random.share() * width) as i32;
            plants.push(Plant {
                foot: [x, ground(x) + 1],
                height: (height * (0.10 + 0.16 * random.share())) as i32,
                phase: random.share() * 6.0,
                tones: KELP[0],
                leaves: true,
            });
        }
        self.sand(ground);

        // Three gardens, with free sand between them.
        for (number, (place, size)) in [(0.33, 0.8), (0.58, 0.55), (0.92, 1.1)]
            .into_iter()
            .enumerate()
        {
            let middle = (width * place) as i32;
            let floor = ground(middle) + 7;
            let near = |across: f32| middle + (across * size) as i32;
            for (across, down, half) in [(-19.0, 0, 13.0), (16.0, 1, 16.0), (0.0, 4, 20.0)] {
                self.rock(
                    [near(across), floor + down],
                    [half * size, half * size * 0.8],
                    random,
                );
            }
            let coral = |other: usize| CORALS[(number * 2 + other) % CORALS.len()];
            self.branches([near(-22.0), floor - 4], 18.0 * size, coral(0), random);
            self.tubes([near(17.0), floor - 6], size, coral(2), random);
            self.brain([near(-3.0), floor + 3], 9.0 * size, coral(3));
            self.fan([near(34.0), floor + 3], 13.0 * size, coral(1));
            for stalk in 0..4 {
                plants.push(Plant {
                    foot: [
                        near(-34.0 + random.share() * 10.0 + stalk as f32 * 3.0),
                        floor + 3,
                    ],
                    height: (height * (0.16 + 0.2 * random.share()) * size.max(0.7)) as i32,
                    phase: random.share() * 2.0 + place * 9.0,
                    tones: KELP[1],
                    leaves: true,
                });
            }
        }
        for _ in 0..self.width / 40 {
            let x = (random.share() * width) as i32;
            let y = ground(x) + 5 + (random.share() * height * 0.07) as i32;
            for blade in 0..5 {
                plants.push(Plant {
                    foot: [x + blade * 2, y + blade % 2],
                    height: 5 + (random.share() * 8.0) as i32,
                    phase: random.share() + x as f32 * 0.05,
                    tones: KELP[1],
                    leaves: false,
                });
            }
        }
        let place = (width * 0.455) as i32;
        self.computer([place, ground(place) + 9]);

        let streams = [0.21, 0.47, 0.66, 0.90].map(|place| {
            let x = (width * place) as i32;
            Stream {
                foot: [x, ground(x)],
                phase: random.share(),
            }
        });
        (plants, streams.into())
    }

    fn sand(&mut self, ground: impl Fn(i32) -> i32) {
        for x in 0..self.width {
            let top = ground(x);
            for y in top.max(0)..self.height {
                let near = (y - top) as f32 / (self.height - top) as f32;
                // Ripples get wider towards the player.
                let line = near.sqrt() * 26.0 + (x as f32 * 0.045 + near * 3.0).sin() * 1.4;
                let ripple = line.sin() * (0.35 + near * 0.3);
                let tone = 1.0 + near * 0.9 + ripple + (pattern(x, y) - 0.5) * 0.8;
                let tone = if y == top { 2.0 } else { tone };
                self.put(x, y, pick(SAND, tone), Light::Ripple);
            }
        }
        // Pebbles and shells.
        let mut random = Random::new(5);
        for number in 0..self.width / 9 {
            let x = (random.share() * self.width as f32) as i32;
            let top = ground(x) + 3;
            let y = top + (random.share() * (self.height - top) as f32) as i32;
            let [light, dark] = match number % 6 {
                0 => [CORALS[0][3], CORALS[0][1]],
                1 => [[196, 204, 180], SAND[0]],
                _ => [ROCK[3], ROCK[1]],
            };
            for (across, down, color) in [
                (0, 0, light),
                (1, 0, light),
                (0, 1, dark),
                (1, 1, dark),
                (2, 1, dark),
            ] {
                self.dot(x + across, y + down, color);
            }
        }
    }

    /// A round shape, lit from the upper left. `foot` is the middle of its lower edge.
    fn rock(&mut self, foot: [i32; 2], half: [f32; 2], random: &mut Random) {
        let turn = random.share() * 6.0;
        for up in 0..(half[1] * 1.7) as i32 {
            for across in -half[0] as i32 - 2..=half[0] as i32 + 2 {
                let [x, y] = [across as f32 / half[0], up as f32 / (half[1] * 1.45)];
                let angle = y.atan2(x);
                let rough = 1.0 + 0.07 * (angle * 7.0 + turn).sin() + 0.05 * (angle * 13.0).sin();
                if x * x + y * y > rough * rough {
                    continue;
                }
                let at = [foot[0] + across, foot[1] - up];
                let crack = ((x * 5.0 + (y * 6.0 + turn).sin()).sin() * 2.0).round() * 0.22;
                let grain = (pattern(at[0], at[1]) - 0.5) * 0.7;
                self.dot(at[0], at[1], pick(ROCK, y * 2.5 - x + crack + grain + 0.1));
            }
        }
    }

    /// Stag coral: every branch splits in two.
    fn branches(&mut self, foot: [i32; 2], size: f32, tones: Tones, random: &mut Random) {
        let start = foot.map(|part| part as f32);
        let mut open: Vec<([f32; 2], f32, f32)> = [-0.75, -0.2, 0.3, 0.8]
            .map(|lean| (start, lean, size * 0.55))
            .into();
        while let Some((mut at, lean, length)) = open.pop() {
            for step in 0..length as i32 {
                at = [at[0] + lean.sin(), at[1] - lean.cos()];
                let [x, y] = at.map(|part| part.round() as i32);
                let tip = length < size * 0.4 && step as f32 > length - 2.0;
                self.dot(x, y, tones[if tip { 3 } else { 2 }]);
                self.dot(x + 1, y, tones[if tip { 3 } else { 1 }]);
                if length > size * 0.5 {
                    self.dot(x + 2, y, tones[0]);
                }
            }
            if length > size * 0.3 {
                let bend = 0.3 + 0.25 * random.share();
                open.push((at, lean * 0.6 - bend, length * 0.72));
                open.push((at, lean * 0.6 + bend, length * 0.72));
            }
        }
    }

    /// Sponges like pipes, open at the top.
    fn tubes(&mut self, foot: [i32; 2], size: f32, tones: Tones, random: &mut Random) {
        for (number, across) in [-7.0, 6.0, -1.0].into_iter().enumerate() {
            let height = ((13.0 + number as f32 * 2.0 + random.share() * 6.0) * size) as i32;
            let left = foot[0] + (across * size) as i32;
            for up in 0..height {
                for x in 0..5 {
                    let tone = match (height - up, x) {
                        (1, 0 | 4) => continue,
                        (1, _) => 0,
                        (2, _) | (_, 0) => 3,
                        (_, 4) => 0,
                        _ if up % 5 == 2 => 1,
                        _ => 2,
                    };
                    self.dot(left + x, foot[1] - up, tones[tone]);
                }
            }
        }
    }

    /// Brain coral: half a ball with winding grooves.
    fn brain(&mut self, foot: [i32; 2], half: f32, tones: Tones) {
        for up in 0..half as i32 {
            for across in -half as i32..=half as i32 {
                let [a, b] = [across as f32, up as f32];
                let [x, y] = [a / half, b / (half * 0.85)];
                if x * x + y * y > 1.0 {
                    continue;
                }
                let groove = (a * 0.9 + (b * 1.1).sin() * 1.5).sin() > 0.35;
                let light = (y * 2.2 - x * 0.8 + 0.9).clamp(1.0, 3.0) as usize;
                let tone = light - usize::from(groove);
                self.dot(foot[0] + across, foot[1] - up, tones[tone]);
            }
        }
    }

    /// A flat fan with holes.
    fn fan(&mut self, foot: [i32; 2], size: f32, tones: Tones) {
        for up in 0..size as i32 {
            for across in -size as i32..=size as i32 {
                let [a, b] = [across as f32, up as f32];
                let far = a.hypot(b);
                let angle = a.atan2(b);
                if far > size * (0.88 + 0.1 * (angle * 9.0).cos()) || angle.abs() > 1.15 {
                    continue;
                }
                let tone = if far > size - 2.5 {
                    3
                } else if (angle * 12.0).cos() > 0.45 || far < 4.0 {
                    2
                } else if (far * 1.5).sin() > 0.55 {
                    1
                } else {
                    continue;
                };
                self.dot(foot[0] + across, foot[1] - up, tones[tone]);
            }
        }
    }

    /// Fills a shape. `color` gets the place of the dot.
    fn fill(&mut self, corners: &[[f32; 2]], color: impl Fn(i32, i32) -> Color) {
        let low = corners.iter().map(|it| it[1]).fold(f32::MAX, f32::min) as i32;
        let high = corners.iter().map(|it| it[1]).fold(f32::MIN, f32::max) as i32;
        for y in low..=high {
            let line = y as f32 + 0.5;
            let mut cuts: Vec<f32> = corners
                .iter()
                .zip(corners.iter().cycle().skip(1))
                .filter(|(a, b)| (a[1] > line) != (b[1] > line))
                .map(|(a, b)| a[0] + (line - a[1]) / (b[1] - a[1]) * (b[0] - a[0]))
                .collect();
            cuts.sort_by(f32::total_cmp);
            for pair in cuts.as_chunks::<2>().0 {
                for x in pair[0].round() as i32..pair[1].round() as i32 {
                    self.put(x, y, color(x, y), Light::Beam);
                }
            }
        }
    }

    /// An old ship that lies on the ground, half behind a hill.
    fn wreck(&mut self, [left, floor]: [i32; 2]) {
        // It leans to one side.
        let at = |[x, y]: [f32; 2]| [left as f32 + x + y * 0.16, floor as f32 + y - x * 0.16];
        let [darkest, dark, base, light] = WRECK;
        let beam = |from: [f32; 2], to: [f32; 2], thick: f32| {
            let [x, y] = [to[0] - from[0], to[1] - from[1]];
            let half = thick / 2.0 / x.hypot(y);
            let [x, y] = [-y * half, x * half];
            [
                at([from[0] + x, from[1] + y]),
                at([to[0] + x, to[1] + y]),
                at([to[0] - x, to[1] - y]),
                at([from[0] - x, from[1] - y]),
            ]
        };
        // Masts, yards and the pole at the bow.
        for (from, to, thick) in [
            ([30.0, -18.0], [30.0, -72.0], 3.0),
            ([16.0, -58.0], [45.0, -58.0], 2.0),
            ([20.0, -42.0], [41.0, -42.0], 2.0),
            ([62.0, -18.0], [62.0, -46.0], 3.0),
            ([62.0, -46.0], [78.0, -34.0], 2.0),
            ([92.0, -25.0], [114.0, -36.0], 2.0),
        ] {
            self.fill(&beam(from, to, thick), |_, _| dark);
        }
        // Ropes.
        for (from, to) in [
            ([30.0, -70.0], [4.0, -28.0]),
            ([30.0, -70.0], [62.0, -44.0]),
            ([62.0, -44.0], [92.0, -26.0]),
        ] {
            for step in 0..60 {
                let share = step as f32 / 59.0;
                let sag = (share * std::f32::consts::PI).sin() * 4.0;
                let [x, y] = at([
                    from[0] + (to[0] - from[0]) * share,
                    from[1] + (to[1] - from[1]) * share + sag,
                ]);
                self.put(x as i32, y as i32, dark, Light::Beam);
            }
        }
        // What is left of a sail.
        let sail = [
            [19.0, -57.0],
            [42.0, -57.0],
            [40.0, -47.0],
            [34.0, -50.0],
            [29.0, -44.0],
            [24.0, -49.0],
            [20.0, -45.0],
        ];
        self.fill(&sail.map(at), |x, y| {
            if pattern(x, y) < 0.4 { light } else { base }
        });
        let hull = [
            [-4.0, -34.0],
            [12.0, -33.0],
            [16.0, -20.0],
            [50.0, -17.0],
            [80.0, -20.0],
            [96.0, -29.0],
            [92.0, -12.0],
            [80.0, 8.0],
            [6.0, 8.0],
            [-1.0, -10.0],
        ];
        self.fill(&hull.map(at), |x, y| {
            // Planks follow the lean of the ship.
            let row = y + (x - left) * 4 / 25;
            match row.rem_euclid(5) {
                0 => darkest,
                1 => base,
                _ if (x + row.div_euclid(5) * 13).rem_euclid(29) == 0 => darkest,
                _ => dark,
            }
        });
        // The rail.
        for [from, to] in [
            [[-5.0, -34.0], [13.0, -33.0]],
            [[15.0, -20.0], [50.0, -17.0]],
            [[50.0, -17.0], [80.0, -20.0]],
            [[80.0, -20.0], [97.0, -30.0]],
        ] {
            self.fill(&beam(from, to, 2.0), |_, _| light);
        }
        // A hole in the side, and windows.
        let hole = [
            [54.0, -9.0],
            [60.0, -12.0],
            [66.0, -8.0],
            [72.0, -9.0],
            [70.0, 1.0],
            [58.0, 3.0],
        ];
        self.fill(&hole.map(at), |_, _| darkest);
        for [x, y, side] in [
            [2.0, -28.0, 6.0],
            [22.0, -11.0, 4.0],
            [32.0, -11.0, 4.0],
            [42.0, -11.0, 4.0],
        ] {
            let window = [[x, y], [x + side, y], [x + side, y + side], [x, y + side]];
            self.fill(&window.map(at), |_, _| darkest);
        }
    }

    fn computer(&mut self, [left, floor]: [i32; 2]) {
        for (up, row) in (0..).zip(COMPUTER.trim().lines().rev()) {
            for (across, letter) in (0..).zip(row.chars()) {
                let color = match letter {
                    'l' => [170, 178, 154],
                    'b' => [134, 146, 134],
                    'd' => [84, 100, 104],
                    'k' => [34, 52, 66],
                    's' => [26, 70, 92],
                    'w' => [136, 220, 210],
                    'g' => [120, 200, 130],
                    _ => continue,
                };
                // It sank in on one side.
                self.dot(left + across, floor - up + across / 9, color);
            }
        }
        // Sand in front of its foot.
        for x in -3i32..27 {
            for y in 0..4 {
                if (x * x * 7 + y).rem_euclid(5) < 3 + y {
                    let tone = if y > 1 { SAND[2] } else { SAND[1] };
                    self.put(left + x, floor + y, tone, Light::Ripple);
                }
            }
        }
    }
}

fn pick(tones: Tones, tone: f32) -> Color {
    tones[tone.round().clamp(0.0, 3.0) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(picture: &Picture, alpha: u8) -> bool {
        picture
            .pixels
            .iter()
            .skip(3)
            .step_by(4)
            .all(|it| *it == alpha)
    }

    #[test]
    fn the_water_covers_everything_or_nothing() {
        // A normal, an upright, a wide and a tiny screen.
        for size in [
            [2560.0, 1440.0],
            [1080.0, 1880.0],
            [3440.0, 1400.0],
            [30.0, 20.0],
        ] {
            let scenery = Scenery::new(size, 5.0);
            let mut picture = scenery.blank();
            for number in 0..100 {
                let time = number as f32 * 1.37;
                scenery.paint(&mut picture, time, 1.0);
                assert!(all(&picture, 255), "the desktop shows through");
                scenery.paint(&mut picture, time, 0.0);
                assert!(all(&picture, 0), "water is left");
            }
        }
    }

    /// Runs the ocean like the game for some seconds. Returns how many pictures came.
    fn run(ocean: &mut Ocean, seconds: f32) -> usize {
        let frames = (seconds * 200.0) as usize;
        (0..frames)
            .filter(|_| {
                std::thread::sleep(std::time::Duration::from_millis(5));
                ocean.step(1.0 / 200.0).is_some()
            })
            .count()
    }

    #[test]
    fn it_rises_rests_and_runs_off() {
        let mut ocean = Ocean::new([400.0, 300.0], 5.0);
        assert!(run(&mut ocean, FLOOD + 0.1) > 50, "it rises smoothly");
        assert!(all(ocean.shown.as_ref().unwrap(), 255));
        let pictures = run(&mut ocean, 1.0);
        assert!((10..=21).contains(&pictures), "{pictures}");
        ocean.rises = false;
        ocean.step(0.1);
        assert!(!ocean.is_dry());
        // It can turn around on the way.
        ocean.rises = true;
        ocean.step(FLOOD);
        ocean.rises = false;
        ocean.step(FLOOD);
        assert!(ocean.is_dry());
    }

    /// Writes pictures to `target/ocean`, to look at them without the game.
    #[test]
    #[ignore = "writes files"]
    fn write_ocean() {
        std::fs::create_dir_all("target/ocean").unwrap();
        for (name, size, seconds) in [
            ("rising", [2560.0, 1440.0], FLOOD * 0.5),
            ("full", [2560.0, 1440.0], 8.0),
            ("later", [2560.0, 1440.0], 21.0),
            ("upright", [1440.0, 2560.0], 8.0),
        ] {
            let scenery = Scenery::new(size, (size[1] / 288.0).round());
            let mut ocean = scenery.blank();
            let start = std::time::Instant::now();
            scenery.paint(&mut ocean, seconds, (seconds / FLOOD).min(1.0));
            println!("{name}: {:?}", start.elapsed());
            let mut file = format!("P6 {} {} 255\n", ocean.width, ocean.height).into_bytes();
            file.extend(ocean.pixels.chunks(4).flat_map(|it| [it[2], it[1], it[0]]));
            std::fs::write(format!("target/ocean/{name}.ppm"), file).unwrap();
        }
    }
}
