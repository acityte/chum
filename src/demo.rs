//! `--demo`: swims a fixed path and measures how evenly the frames come.

use std::time::Instant;

pub struct Demo {
    seconds: f32,
    clock: f32,
    frames: Vec<Instant>,
}

impl Demo {
    /// Reads the arguments. No arguments means the real game.
    pub fn from_args(mut args: impl Iterator<Item = String>) -> Result<Option<Self>, String> {
        const USAGE: &str = "Usage: chum [--demo <1 to 600 seconds>]";
        match (args.next().as_deref(), args.next(), args.next()) {
            (None, _, _) => Ok(None),
            (Some("--demo"), Some(seconds), None) => match seconds.parse::<f32>() {
                Ok(seconds) if (1.0..=600.0).contains(&seconds) => Ok(Some(Self {
                    seconds,
                    clock: 0.0,
                    frames: Vec::new(),
                })),
                _ => Err(USAGE.into()),
            },
            _ => Err(USAGE.into()),
        }
    }

    /// Where the pretend mouse is for this frame. `None` when the time is up.
    pub fn next(&mut self, refresh: f32) -> Option<[f32; 2]> {
        let now = Instant::now();
        if self
            .frames
            .first()
            .is_some_and(|first| (now - *first).as_secs_f32() > self.seconds)
        {
            return None;
        }
        self.frames.push(now);
        self.clock += refresh;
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

    fn read(args: &[&str]) -> Result<Option<Demo>, String> {
        Demo::from_args(args.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn arguments() {
        assert!(read(&[]).unwrap().is_none());
        assert_eq!(read(&["--demo", "10"]).unwrap().unwrap().seconds, 10.0);
        for bad in [
            &["--demo"][..],
            &["--demo", "0"],
            &["--demo", "NaN"],
            &["--demo", "5", "x"],
            &["--help"],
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
