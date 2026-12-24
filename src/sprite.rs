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

/// How a kind of fish looks and moves. Sizes and speeds are in pixels of the drawing.
pub struct Species {
    pub size: [f32; 2],
    /// Number of colors it comes in.
    pub coats: usize,
    /// Speed per second.
    pub speed: f32,
    /// How fast the tail beats, in radians per second.
    pub beats: f32,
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

/// The shark, and the shark with its mouth open. Both have the same size.
const SHARK: [(&str, &[Coat]); 2] = [
    (include_str!("../assets/shark.txt"), &[BLUE]),
    (include_str!("../assets/shark_bite.txt"), &[BLUE]),
];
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
        .map(|(text, coats, speed, beats)| Species {
            size: measure(text).map(|side| side as f32),
            coats: coats.len(),
            speed: *speed,
            beats: *beats,
        })
        .collect()
}

/// A drawing to show.
#[derive(Clone, Copy)]
pub enum Art {
    Shark,
    SharkBite,
    /// A kind of fish and the number of its color.
    Fish(Kind, usize),
}

/// Left, top, width and height of a drawing on the sheet.
pub type Place = [u32; 4];

/// All drawings in all colors on one picture, in premultiplied BGRA for Direct2D.
pub struct Sheet {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// The two sharks first, then the kinds in order. One place per color.
    places: Vec<Vec<Place>>,
}

impl Sheet {
    pub fn new() -> Self {
        let fish = FISH.iter().map(|(text, coats, _, _)| (*text, *coats));
        let drawings: Vec<(&str, &[Coat])> = SHARK.into_iter().chain(fish).collect();
        // One row per drawing, one column per color, with an empty pixel between them.
        let mut places = Vec::new();
        let [mut width, mut height] = [0, 0];
        for (text, coats) in &drawings {
            let [w, h] = measure(text);
            let row = (0..coats.len() as u32).map(|coat| [coat * (w + 1), height, w, h]);
            places.push(row.collect::<Vec<Place>>());
            width = width.max(coats.len() as u32 * (w + 1));
            height += h + 1;
        }
        let mut pixels = vec![0; (width * height * 4) as usize];
        for ((text, coats), row) in drawings.iter().zip(&places) {
            for (coat, [left, top, w, _]) in coats.iter().zip(row) {
                let drawing = paint(text, coat).expect("the drawings are valid");
                for (y, line) in drawing.chunks_exact(*w as usize * 4).enumerate() {
                    let start = (((top + y as u32) * width + left) * 4) as usize;
                    pixels[start..start + line.len()].copy_from_slice(line);
                }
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
            Art::Shark => self.places[0][0],
            Art::SharkBite => self.places[1][0],
            Art::Fish(kind, coat) => self.places[2 + kind as usize][coat],
        }
    }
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
                let [left, top, width, height] = sheet.place(Art::Fish(kind, coat));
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
        let [closed, open] = [Art::Shark, Art::SharkBite].map(|art| sheet.place(art));
        assert_eq!(closed[2..], open[2..]);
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
