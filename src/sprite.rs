//! Pixel art stored as text, one letter per pixel. Everything faces right.

/// What swims in the tank, from little memory to a lot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Minnow,
    Reef,
    Snapper,
    Tuna,
    Grouper,
    Whale,
}

impl Kind {
    /// How big a meal it is, from 0 to 1. Everything about a bite follows from this.
    pub fn heft(self) -> f32 {
        [0.0, 0.15, 0.3, 0.45, 0.7, 1.0][self as usize]
    }
}

/// How a kind of fish looks and moves. Sizes and speeds are in pixels of the drawing.
pub struct Species {
    pub size: [f32; 2],
    /// Number of colors it comes in.
    pub coats: usize,
    /// Speed per second.
    pub speed: f32,
    /// How fast the tail beats, in radians per second.
    pub beats: f32,
    /// How many bites it takes to eat it.
    pub bites: u8,
}

/// Four steps of one color, from dark to light.
type Coat = [[u8; 3]; 4];

/// Only the shark is blue, so the player never mistakes a fish for it.
const BLUE: Coat = [
    [41, 78, 112],
    [58, 111, 150],
    [79, 143, 184],
    [123, 188, 217],
];
/// Inside of a fish.
const FLESH: [u8; 3] = [246, 158, 146];
const SLATE: Coat = [[38, 54, 84], [56, 80, 118], [82, 112, 152], [122, 154, 188]];
const COLORS: [Coat; 6] = [
    [[150, 62, 30], [204, 92, 36], [238, 130, 52], [252, 178, 92]],
    [
        [150, 104, 24],
        [206, 152, 36],
        [242, 196, 62],
        [252, 226, 126],
    ],
    [
        [134, 40, 62],
        [188, 62, 80],
        [226, 96, 104],
        [246, 150, 146],
    ],
    [
        [22, 92, 98],
        [34, 128, 128],
        [60, 170, 160],
        [126, 212, 194],
    ],
    [
        [74, 50, 120],
        [106, 78, 164],
        [144, 114, 204],
        [188, 166, 234],
    ],
    [[44, 92, 52], [66, 130, 66], [106, 172, 88], [164, 212, 130]],
];

/// The shark with its mouth closed, and then more and more open. All have the same size.
const SHARK: [(&str, &[Coat]); 4] = [
    (include_str!("../assets/shark.txt"), &[BLUE]),
    (include_str!("../assets/shark_1.txt"), &[BLUE]),
    (include_str!("../assets/shark_2.txt"), &[BLUE]),
    (include_str!("../assets/shark_3.txt"), &[BLUE]),
];
/// From a small fish to a whale.
const BONES: [(&str, &[Coat]); 4] = [
    (include_str!("../assets/bone_1.txt"), &[BLUE]),
    (include_str!("../assets/bone_2.txt"), &[BLUE]),
    (include_str!("../assets/bone_3.txt"), &[BLUE]),
    (include_str!("../assets/bone_4.txt"), &[BLUE]),
];
/// How many bites each kind takes, in the order of `Kind`.
const BITES: [u8; 6] = [1, 2, 2, 3, 4, 6];
/// Drawing, colors, speed and tail beat, in the order of `Kind`.
const FISH: [(&str, &[Coat], f32, f32); 6] = [
    (include_str!("../assets/minnow.txt"), &COLORS, 22.0, 15.0),
    (include_str!("../assets/reef.txt"), &COLORS, 17.0, 11.0),
    (include_str!("../assets/snapper.txt"), &COLORS, 14.0, 8.0),
    (include_str!("../assets/tuna.txt"), &COLORS, 16.0, 8.0),
    (include_str!("../assets/grouper.txt"), &COLORS, 9.0, 4.5),
    (include_str!("../assets/whale.txt"), &[SLATE], 7.0, 2.2),
];

/// All kinds, in the order of `Kind`.
pub fn species() -> Vec<Species> {
    FISH.iter()
        .zip(BITES)
        .map(|((text, coats, speed, beats), bites)| Species {
            size: measure(text).map(|side| side as f32),
            coats: coats.len(),
            speed: *speed,
            beats: *beats,
            bites,
        })
        .collect()
}

/// A drawing to show.
#[derive(Clone, Copy)]
pub enum Art {
    /// How far the mouth is open, from 0 to 3.
    Shark(usize),
    Bone(Kind),
    /// A kind of fish and the number of its color.
    Fish(Kind, usize, Shape),
}

/// What is left of a fish.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Whole,
    /// It got away, with the mark of the teeth in its back.
    Marked,
    /// This many bites are gone, from the nose or from the tail.
    Eaten {
        bites: u8,
        nose: bool,
    },
}

impl Shape {
    /// All shapes of a fish that takes this many bites, in the order of the sheet.
    fn all(bites: u8) -> impl Iterator<Item = Self> {
        let eaten =
            (1..bites).flat_map(|bites| [false, true].map(|nose| Self::Eaten { bites, nose }));
        [Self::Whole, Self::Marked].into_iter().chain(eaten)
    }

    fn number(self) -> usize {
        match self {
            Self::Whole => 0,
            Self::Marked => 1,
            Self::Eaten { bites, nose } => 2 * bites as usize + nose as usize,
        }
    }
}

/// The colors of the crumbs of a fish, from 0 to 1.
pub fn crumbs(kind: Kind, coat: usize) -> [[f32; 3]; 4] {
    let [_, dark, base, light] = FISH[kind as usize].1[coat];
    [base, FLESH, light, dark].map(|color| color.map(|part| part as f32 / 255.0))
}

/// Left, top, width and height of a drawing on the sheet.
pub type Place = [u32; 4];

/// All drawings in all colors on one picture, in premultiplied BGRA for Direct2D.
pub struct Sheet {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// The sharks, the bones, then the kinds in order. One place per color and shape.
    places: Vec<Vec<Place>>,
}

impl Sheet {
    pub fn new() -> Self {
        // One row per drawing, one column per color and shape.
        let plain = SHARK.into_iter().chain(BONES);
        let mut rows: Vec<Vec<(String, &Coat)>> = plain
            .map(|(text, coats)| vec![(text.to_owned(), &coats[0])])
            .collect();
        for ((text, coats, _, _), bites) in FISH.iter().zip(BITES) {
            let shapes: Vec<String> = Shape::all(bites)
                .map(|shape| shaped(text, shape, bites))
                .collect();
            let row = coats
                .iter()
                .flat_map(|coat| shapes.iter().map(move |shape| (shape.clone(), coat)));
            rows.push(row.collect());
        }

        // An empty pixel between them.
        let mut places = Vec::new();
        let [mut width, mut height] = [0, 0];
        for row in &rows {
            let [w, h] = measure(&row[0].0);
            let row = 0..row.len() as u32;
            width = width.max(row.end * (w + 1));
            places.push(
                row.map(|x| [x * (w + 1), height, w, h])
                    .collect::<Vec<Place>>(),
            );
            height += h + 1;
        }
        let mut pixels = vec![0; (width * height * 4) as usize];
        for ((text, coat), [left, top, w, _]) in rows.iter().flatten().zip(places.iter().flatten())
        {
            let drawing = paint(text, coat).expect("the drawings are valid");
            for (y, line) in drawing.chunks_exact(*w as usize * 4).enumerate() {
                let start = (((top + y as u32) * width + left) * 4) as usize;
                pixels[start..start + line.len()].copy_from_slice(line);
            }
        }
        Self {
            width,
            height,
            pixels,
            places,
        }
    }

    pub fn place(&self, art: Art) -> Place {
        match art {
            Art::Shark(jaw) => self.places[jaw][0],
            Art::Bone(kind) => {
                let size = [0, 0, 1, 1, 2, 3][kind as usize];
                self.places[SHARK.len() + size][0]
            }
            Art::Fish(kind, coat, shape) => {
                let shapes = Shape::all(BITES[kind as usize]).count();
                self.places[SHARK.len() + BONES.len() + kind as usize]
                    [coat * shapes + shape.number()]
            }
        }
    }
}

/// The drawing with a piece bitten out of it. The edge has the round marks of teeth.
fn shaped(text: &str, shape: Shape, bites: u8) -> String {
    let [width, height] = measure(text).map(|side| side as f32);
    let size = height.min(width);
    // How deep a point is inside the bite. Below 0 it is still fish.
    let depth = |x: f32, y: f32| match shape {
        Shape::Whole => -9.0,
        Shape::Marked => {
            // Two overlapping round bites in the back.
            let round = |along: f32, radius: f32| {
                let top = height * 0.12;
                radius * size - (x - width * along).hypot(y - top)
            };
            round(0.40, 0.30).max(round(0.52, 0.26))
        }
        Shape::Eaten { bites: gone, nose } => {
            let x = if nose { width - 1.0 - x } else { x };
            let teeth = (size / 4.0).max(4.0);
            let round = ((y / teeth).fract() * std::f32::consts::PI).sin() * teeth * 0.4;
            width * gone as f32 / bites as f32 + round - x
        }
    };
    let mut result = String::new();
    for (y, row) in text.lines().enumerate() {
        for (x, letter) in row.chars().enumerate() {
            let depth = depth(x as f32, y as f32);
            result.push(match letter {
                '.' => '.',
                _ if depth > 0.0 => '.',
                _ if depth > -1.0 => 'o',
                'o' => 'o',
                _ if depth > -3.0 => 'f',
                _ => letter,
            });
        }
        result.push('\n');
    }
    result
}

fn measure(text: &str) -> [u32; 2] {
    let width = text.lines().next().map_or(0, str::len);
    [width as u32, text.lines().count() as u32]
}

fn color(letter: char, [darkest, dark, base, light]: &Coat) -> Option<[u8; 3]> {
    Some(match letter {
        'k' => *darkest,
        'm' => *dark,
        'b' => *base,
        'l' => *light,
        // Outline.
        'o' => [20, 24, 43],
        // Belly, its shade and its folds.
        'w' => [243, 246, 243],
        's' => [190, 206, 216],
        'g' => [150, 170, 186],
        'f' => FLESH,
        // Inside of the mouth.
        'r' => [92, 34, 52],
        // Glint in the eye.
        't' => [255, 255, 255],
        _ => return None,
    })
}

fn paint(text: &str, coat: &Coat) -> Result<Vec<u8>, String> {
    let [width, height] = measure(text);
    if width == 0 {
        return Err("the drawing is empty".into());
    }
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for (y, row) in text.lines().enumerate() {
        if row.len() != width as usize {
            return Err(format!("row {y} is {} wide, not {width}", row.len()));
        }
        for (x, letter) in row.chars().enumerate() {
            match (letter, color(letter, coat)) {
                ('.', _) => pixels.extend([0; 4]),
                (_, Some([red, green, blue])) => pixels.extend([blue, green, red, 255]),
                _ => return Err(format!("unknown letter {letter:?} at {x},{y}")),
            }
        }
    }
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 6] = [
        Kind::Minnow,
        Kind::Reef,
        Kind::Snapper,
        Kind::Tuna,
        Kind::Grouper,
        Kind::Whale,
    ];

    #[test]
    fn every_drawing_lands_on_the_sheet() {
        let sheet = Sheet::new();
        let alpha = |x: u32, y: u32| sheet.pixels[((y * sheet.width + x) * 4) as usize + 3];
        for (kind, species) in KINDS.into_iter().zip(species()) {
            for coat in 0..species.coats {
                let [left, top, width, height] = sheet.place(Art::Fish(kind, coat, Shape::Whole));
                assert_eq!([width as f32, height as f32], species.size);
                let solid = (0..width * height)
                    .filter(|index| alpha(left + index % width, top + index / width) == 255)
                    .count();
                assert!(solid * 3 > (width * height) as usize, "{kind:?} {coat}");
                // The gap that keeps a neighbor from bleeding in.
                assert!((0..height).all(|y| alpha(left + width, top + y) == 0));
            }
        }
    }

    #[test]
    fn the_open_mouth_belongs_to_the_same_shark() {
        let sheet = Sheet::new();
        for jaw in 0..4 {
            assert_eq!(sheet.place(Art::Shark(jaw))[2..], [65, 36]);
        }
    }

    #[test]
    fn every_bite_leaves_less_fish() {
        let sheet = Sheet::new();
        let solid = |art: Art| {
            let [left, top, width, height] = sheet.place(art);
            (0..width * height)
                .filter(|index| {
                    let [x, y] = [left + index % width, top + index / width];
                    sheet.pixels[((y * sheet.width + x) * 4) as usize + 3] == 255
                })
                .count()
        };
        for (kind, species) in KINDS.into_iter().zip(species()) {
            let coat = species.coats - 1;
            let whole = solid(Art::Fish(kind, coat, Shape::Whole));
            let marked = solid(Art::Fish(kind, coat, Shape::Marked));
            assert!(marked < whole && marked * 2 > whole, "{kind:?}");
            for nose in [false, true] {
                let mut before = whole;
                for bites in 1..species.bites {
                    let left = solid(Art::Fish(kind, coat, Shape::Eaten { bites, nose }));
                    assert!(left > 0 && left < before, "{kind:?} {bites}");
                    before = left;
                }
            }
        }
    }

    #[test]
    fn more_memory_is_a_bigger_fish() {
        let areas: Vec<f32> = species().iter().map(|s| s.size[0] * s.size[1]).collect();
        assert!(areas.is_sorted(), "{areas:?}");
    }

    #[test]
    fn letters_become_pixels() {
        let pixels = paint(".k\nw.\n", &BLUE).unwrap();
        assert_eq!(pixels[0..8], [0, 0, 0, 0, 112, 78, 41, 255]);
    }

    #[test]
    fn bad_drawings_are_refused() {
        assert!(paint("", &BLUE).is_err());
        assert!(paint("..\n.\n", &BLUE).is_err());
        assert!(paint(".?\n", &BLUE).is_err());
    }
}
