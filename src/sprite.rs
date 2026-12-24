//! Pixel art stored as text, one letter per pixel.

/// A picture in premultiplied BGRA, ready for Direct2D.
pub struct Sprite {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// The player, facing right.
pub fn shark() -> Sprite {
    parse(include_str!("../assets/shark.txt")).expect("the shark drawing is valid")
}

fn color(letter: char) -> Option<[u8; 3]> {
    Some(match letter {
        // Outline, then the blues from dark to light.
        'o' => [20, 24, 43],
        'k' => [41, 78, 112],
        'm' => [58, 111, 150],
        'b' => [79, 143, 184],
        'l' => [123, 188, 217],
        // Belly and its shade.
        'w' => [243, 246, 243],
        's' => [190, 206, 216],
        // Mouth, gums and teeth.
        'r' => [110, 28, 48],
        'p' => [236, 130, 142],
        't' => [255, 255, 255],
        _ => return None,
    })
}

fn parse(text: &str) -> Result<Sprite, String> {
    let rows: Vec<&str> = text.lines().collect();
    let width = rows.first().map_or(0, |row| row.len());
    if width == 0 {
        return Err("the drawing is empty".into());
    }
    let mut pixels = Vec::with_capacity(width * rows.len() * 4);
    for (y, row) in rows.iter().enumerate() {
        if row.len() != width {
            return Err(format!("row {y} is {} wide, not {width}", row.len()));
        }
        for (x, letter) in row.chars().enumerate() {
            match (letter, color(letter)) {
                ('.', _) => pixels.extend([0; 4]),
                (_, Some([red, green, blue])) => pixels.extend([blue, green, red, 255]),
                _ => return Err(format!("unknown letter {letter:?} at {x},{y}")),
            }
        }
    }
    Ok(Sprite {
        width: width as u32,
        height: rows.len() as u32,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shark_is_complete() {
        let shark = shark();
        assert_eq!(
            shark.pixels.len(),
            (shark.width * shark.height * 4) as usize
        );
    }

    #[test]
    fn letters_become_pixels() {
        let sprite = parse(".r\nw.\n").unwrap();
        assert_eq!((sprite.width, sprite.height), (2, 2));
        assert_eq!(sprite.pixels[0..8], [0, 0, 0, 0, 48, 28, 110, 255]);
    }

    #[test]
    fn bad_drawings_are_refused() {
        assert!(parse("").is_err());
        assert!(parse("..\n.\n").is_err());
        assert!(parse(".?\n").is_err());
    }
}
