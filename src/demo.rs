//! `--demo`: swims a fixed path and measures how evenly the frames come.

use std::time::Instant;

use crate::programs::{Id, Program};

pub struct Demo {
    seconds: f32,
    clock: f32,
    frames: Vec<Instant>,
}

/// What to start.
pub enum Mode {
    /// The game. For tests it can be limited to one program, by its path in lower case:
    /// nothing else is shown and nothing else can be bitten.
    Game(Option<String>),
    Demo(Demo),
}

impl Mode {
    /// Reads the arguments. No arguments means the real game.
    pub fn from_args(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        const USAGE: &str =
            "Usage: chum [--demo <1 to 600 seconds> | --only <full path of a program>]";
        match (args.next().as_deref(), args.next(), args.next()) {
            (None, _, _) => Ok(Self::Game(None)),
            (Some("--only"), Some(path), None) if path.contains(":\\") => {
                Ok(Self::Game(Some(path.to_lowercase())))
            }
            (Some("--demo"), Some(seconds), None) => match seconds.parse::<f32>() {
                Ok(seconds) if (1.0..=600.0).contains(&seconds) => Ok(Self::Demo(Demo {
                    seconds,
                    clock: 0.0,
                    frames: Vec::new(),
                })),
                _ => Err(USAGE.into()),
            },
            _ => Err(USAGE.into()),
        }
    }
}

impl Demo {
    /// A full tank that is the same on every PC.
    pub fn programs() -> Vec<Program> {
        [
            ("Browser", 3100),
            ("Game", 1700),
            ("Chat", 820),
            ("Video editor", 640),
            ("Music", 410),
            ("Code editor", 330),
            ("Mail", 260),
            ("Photos", 190),
            ("Launcher", 170),
            ("Notes", 120),
            ("Terminal", 85),
            ("Calculator", 30),
        ]
        .into_iter()
        .zip(1..)
        .map(|((name, megabytes), number)| Program {
            id: Id {
                process: number,
                started: 0,
            },
            name: name.into(),
            memory: megabytes << 20,
        })
        .collect()
    }

    /// Where the pretend mouse is for this frame. `None` when the time is up.
    pub fn next(&mut self, step: f32) -> Option<[f32; 2]> {
        let now = Instant::now();
        if self
            .frames
            .first()
            .is_some_and(|first| (now - *first).as_secs_f32() > self.seconds)
        {
            return None;
        }
        self.frames.push(now);
        self.clock += step;
        // A figure that visits every direction, inside a 1080p screen.
        Some([
            960.0 + 700.0 * (self.clock * 1.1).sin(),
            540.0 + 330.0 * (self.clock * 1.7).sin(),
        ])
    }

    pub fn report(&self, refresh: f32) -> String {
        let gaps: Vec<f32> = self
            .frames
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).as_secs_f32())
            .collect();
        summary(&gaps, refresh)
    }
}

fn summary(gaps: &[f32], refresh: f32) -> String {
    if gaps.is_empty() {
        return "No frames.".into();
    }
    let mut sorted = gaps.to_vec();
    sorted.sort_by(f32::total_cmp);
    let at = |share: f32| sorted[((sorted.len() - 1) as f32 * share) as usize] * 1000.0;
    // Every refresh that passed without a new frame.
    let missed: f32 = gaps
        .iter()
        .map(|gap| (gap / refresh).round().max(1.0) - 1.0)
        .sum();
    let total = gaps.len() as f32 + missed;
    format!(
        "Screen: {:.0} Hz ({:.2} ms per refresh)\n\
         Frames: {} ({:.1} per second)\n\
         Gap between frames: median {:.2} ms, 99% under {:.2} ms, longest {:.2} ms\n\
         Refreshes without a new frame: {missed:.0} of {total:.0} ({:.2}%)",
        1.0 / refresh,
        refresh * 1000.0,
        gaps.len(),
        gaps.len() as f32 / gaps.iter().sum::<f32>(),
        at(0.5),
        at(0.99),
        at(1.0),
        missed / total * 100.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Result<Mode, String> {
        Mode::from_args(args.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn arguments() {
        assert!(matches!(read(&[]), Ok(Mode::Game(None))));
        assert!(matches!(read(&["--demo", "10"]), Ok(Mode::Demo(demo)) if demo.seconds == 10.0));
        let only = read(&["--only", r"C:\Dummy.exe"]);
        assert!(matches!(only, Ok(Mode::Game(Some(path))) if path == r"c:\dummy.exe"));
        for bad in [
            &["--demo"][..],
            &["--demo", "0"],
            &["--demo", "NaN"],
            &["--demo", "5", "x"],
            &["--help"],
            &["--only"],
            &["--only", "dummy.exe"],
        ] {
            assert!(read(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn missed_refreshes_are_counted() {
        // Four refreshes of 10 ms: the third gap is two refreshes long.
        let text = summary(&[0.010, 0.0101, 0.020], 0.010);
        assert!(text.contains("new frame: 1 of 4 (25.00%)"), "{text}");
    }
}
