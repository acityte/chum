//! What Chum remembers between starts, in one small text file.

use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub practice: bool,
    pub muted: bool,
    /// The ocean covers the desktop.
    pub ocean: bool,
}

impl Default for Settings {
    /// The first start is practice, so that a curious click closes nothing.
    fn default() -> Self {
        Self {
            practice: true,
            muted: false,
            ocean: false,
        }
    }
}

fn file() -> Option<PathBuf> {
    let folder = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(folder).join("Chum").join("settings.txt"))
}

impl Settings {
    /// A missing or broken file means the first start.
    pub fn load() -> Self {
        file()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .map_or(Self::default(), |text| Self::read(&text))
    }

    /// If this fails, Chum forgets. That is no reason to bother anyone.
    pub fn save(self) {
        if let Some(file) = file() {
            if let Some(folder) = file.parent() {
                let _ = std::fs::create_dir_all(folder);
            }
            let _ = std::fs::write(file, self.write());
        }
    }

    fn read(text: &str) -> Self {
        let has = |line: &str| text.lines().any(|its| its.trim() == line);
        Self {
            // Only the exact words close real programs.
            practice: !has("mode real"),
            muted: has("sound off"),
            ocean: has("ocean on"),
        }
    }

    fn write(self) -> String {
        let mode = if self.practice { "practice" } else { "real" };
        let sound = if self.muted { "off" } else { "on" };
        let ocean = if self.ocean { "on" } else { "off" };
        format!("mode {mode}\nsound {sound}\nocean {ocean}\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read() {
        for practice in [true, false] {
            for muted in [true, false] {
                for ocean in [true, false] {
                    let settings = Settings {
                        practice,
                        muted,
                        ocean,
                    };
                    assert_eq!(Settings::read(&settings.write()), settings);
                }
            }
        }
    }

    #[test]
    fn anything_unclear_means_practice() {
        for text in ["", "mode", "mode rea", "real", "\0\0\0"] {
            assert_eq!(Settings::read(text), Settings::default(), "{text:?}");
        }
    }
}
