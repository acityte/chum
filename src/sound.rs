//! All sounds, made from noise and sine waves when the game first opens.
//!
//! No sound card, or one that goes away, only means silence.

use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

use windows::Win32::Media::Audio::XAudio2::{
    IXAudio2, IXAudio2MasteringVoice, IXAudio2SourceVoice, XAUDIO2_BUFFER, XAUDIO2_COMMIT_NOW,
    XAUDIO2_END_OF_STREAM, XAUDIO2_USE_DEFAULT_PROCESSOR, XAUDIO2_VOICE_NOSAMPLESPLAYED,
    XAUDIO2_VOICE_STATE, XAudio2CreateWithVersionInfo,
};
use windows::Win32::Media::Audio::{AudioCategory_GameEffects, WAVEFORMATEX};
use windows::core::{PCWSTR, Result};

use crate::tank::Random;

const RATE: u32 = 48_000;
/// This many sounds can play at once.
const VOICES: usize = 10;
/// `WAVE_FORMAT_IEEE_FLOAT`.
const FLOAT: u16 = 3;
/// Windows 10. It picks the newest XAudio2.
const VERSION: u32 = 0x0A00_0000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    /// The shark dashes.
    Whoosh,
    /// The teeth meet and there is nothing between them.
    Snap,
    /// The teeth go through a fish.
    Crunch,
    Chew,
    /// Down it goes.
    Gulp,
    /// The bone comes out.
    Bone,
    /// What a really big meal does.
    Burp,
    Spit,
    /// The teeth hit something they can't bite.
    Clank,
}

const ALL: [Sound; 9] = [
    Sound::Whoosh,
    Sound::Snap,
    Sound::Crunch,
    Sound::Chew,
    Sound::Gulp,
    Sound::Bone,
    Sound::Burp,
    Sound::Spit,
    Sound::Clank,
];

pub struct Speaker {
    // The engine owns the voices and ends them. It drops first.
    engine: IXAudio2,
    _master: IXAudio2MasteringVoice,
    voices: Vec<IXAudio2SourceVoice>,
    random: Random,
}

impl Speaker {
    pub fn new(seed: u64) -> Option<Self> {
        Self::open(seed).ok()
    }

    fn open(seed: u64) -> Result<Self> {
        let format = WAVEFORMATEX {
            wFormatTag: FLOAT,
            nChannels: 1,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 4,
            nBlockAlign: 4,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        // SAFETY: every pointer is valid for its call, and the results are checked.
        unsafe {
            let mut engine = None;
            XAudio2CreateWithVersionInfo(&mut engine, 0, XAUDIO2_USE_DEFAULT_PROCESSOR, VERSION)?;
            let engine = engine.expect("Windows returned success");
            let mut master = None;
            engine.CreateMasteringVoice(
                &mut master,
                0,
                0,
                0,
                PCWSTR::null(),
                None,
                AudioCategory_GameEffects,
            )?;
            let voices = (0..VOICES)
                .map(|_| {
                    let mut voice = None;
                    engine.CreateSourceVoice(&mut voice, &format, 0, 2.0, None, None, None)?;
                    Ok(voice.expect("Windows returned success"))
                })
                .collect::<Result<_>>()?;
            Ok(Self {
                engine,
                _master: master.expect("Windows returned success"),
                voices,
                random: Random::new(seed),
            })
        }
    }

    /// Plays a sound, each time a little higher or lower. `volume` is from 0 to 1, and
    /// `pitch` is 1 for the sound as it was made.
    pub fn play(&mut self, sound: Sound, volume: f32, pitch: f32) {
        let samples = &bank()[sound as usize];
        let ratio = pitch * (0.94 + 0.12 * self.random.share());
        // SAFETY: the samples live as long as the program, and the voices as long as the engine.
        unsafe {
            let idle = self.voices.iter().find(|voice| {
                let mut state = XAUDIO2_VOICE_STATE::default();
                voice.GetState(&mut state, XAUDIO2_VOICE_NOSAMPLESPLAYED);
                state.BuffersQueued == 0
            });
            let Some(voice) = idle else { return };
            let _ = voice.SetVolume(volume, XAUDIO2_COMMIT_NOW);
            let _ = voice.SetFrequencyRatio(ratio, XAUDIO2_COMMIT_NOW);
            let _ = voice.SubmitSourceBuffer(
                &XAUDIO2_BUFFER {
                    Flags: XAUDIO2_END_OF_STREAM,
                    AudioBytes: size_of_val(&samples[..]) as u32,
                    pAudioData: samples.as_ptr().cast(),
                    ..Default::default()
                },
                None,
            );
            let _ = voice.Start(0, XAUDIO2_COMMIT_NOW);
        }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        // SAFETY: the engine is alive. After this no thread reads the samples.
        unsafe { self.engine.StopEngine() };
    }
}

/// All sounds, in the order of `Sound`.
fn bank() -> &'static [Vec<f32>] {
    static BANK: OnceLock<Vec<Vec<f32>>> = OnceLock::new();
    BANK.get_or_init(|| ALL.map(make).into())
}

/// Makes the sounds now, so that the first bite does not wait for them.
pub fn prepare() {
    bank();
}

/// Lets only tones around one pitch through.
struct Band {
    gain: f32,
    back: [f32; 2],
    before: [f32; 2],
    after: [f32; 2],
}

impl Band {
    /// `narrow` is how narrow the band is: 0.7 is wide, 10 rings.
    fn new(pitch: f32, narrow: f32) -> Self {
        let turn = TAU * pitch / RATE as f32;
        let alpha = turn.sin() / (2.0 * narrow);
        let whole = 1.0 + alpha;
        Self {
            gain: alpha / whole,
            back: [-2.0 * turn.cos() / whole, (1.0 - alpha) / whole],
            before: [0.0; 2],
            after: [0.0; 2],
        }
    }

    fn pass(&mut self, sample: f32) -> f32 {
        let result = self.gain * (sample - self.before[1])
            - self.back[0] * self.after[0]
            - self.back[1] * self.after[1];
        self.before = [sample, self.before[0]];
        self.after = [result, self.after[0]];
        result
    }
}

struct Mix {
    samples: Vec<f32>,
    random: Random,
}

impl Mix {
    fn new(seconds: f32) -> Self {
        Self {
            samples: vec![0.0; (seconds * RATE as f32) as usize],
            random: Random::new(77),
        }
    }

    /// Adds a sound from a start time on. `wave` gets the time since then.
    fn add(&mut self, start: f32, mut wave: impl FnMut(f32, &mut Random) -> f32) {
        let first = (start * RATE as f32) as usize;
        for (index, sample) in self.samples.iter_mut().skip(first).enumerate() {
            *sample += wave(index as f32 / RATE as f32, &mut self.random);
        }
    }

    /// A burst of noise around a pitch that dies away.
    fn noise(&mut self, start: f32, pitch: f32, narrow: f32, fade: f32, volume: f32) {
        let mut band = Band::new(pitch, narrow);
        self.add(start, |time, random| {
            let rise = (time / 0.001).min(1.0);
            band.pass(random.share() * 2.0 - 1.0) * rise * (-time / fade).exp() * volume * 3.0
        });
    }

    /// A tone that slides from one pitch to another and dies away.
    fn tone(&mut self, start: f32, [from, to]: [f32; 2], slide: f32, fade: f32, volume: f32) {
        let mut phase = 0.0f32;
        self.add(start, |time, _| {
            let pitch = to + (from - to) * (-time / slide).exp();
            phase = (phase + pitch / RATE as f32) % 1.0;
            let rise = (time / 0.002).min(1.0);
            (phase * TAU).sin() * rise * (-time / fade).exp() * volume
        });
    }

    /// A little rough at the top, as loud as wanted, and silent at both ends.
    fn finish(mut self, rough: f32, peak: f32) -> Vec<f32> {
        let mut middle = 0.0;
        for sample in &mut self.samples {
            // Roughness can push the wave to one side. Pull it back to the middle.
            let now = (*sample * rough).tanh();
            middle += (now - middle) * TAU * 25.0 / RATE as f32;
            *sample = now - middle;
        }
        let loudest = self
            .samples
            .iter()
            .fold(0.001f32, |most, s| most.max(s.abs()));
        let count = self.samples.len();
        let end = (count / 8).min(960);
        for (index, sample) in self.samples.iter_mut().enumerate() {
            let fade = ((count - 1 - index) as f32 / end as f32).min(1.0);
            *sample *= peak / loudest * fade;
        }
        self.samples
    }
}

fn make(sound: Sound) -> Vec<f32> {
    match sound {
        Sound::Whoosh => {
            let mut mix = Mix::new(0.22);
            let [mut low, mut high] = [Band::new(420.0, 0.9), Band::new(1100.0, 1.2)];
            mix.add(0.0, |time, random| {
                let noise = random.share() * 2.0 - 1.0;
                let swell = (time / 0.2 * PI).sin().max(0.0).powi(2);
                (low.pass(noise) + high.pass(noise) * 0.5 * time / 0.2) * swell
            });
            mix.finish(2.0, 0.5)
        }
        Sound::Snap => {
            let mut mix = Mix::new(0.12);
            mix.noise(0.0, 2300.0, 2.0, 0.008, 1.0);
            mix.noise(0.012, 1500.0, 2.0, 0.010, 0.8);
            mix.tone(0.0, [320.0, 140.0], 0.02, 0.018, 0.3);
            mix.finish(1.5, 0.6)
        }
        Sound::Crunch => {
            let mut mix = Mix::new(0.30);
            // The weight of the jaw.
            mix.tone(0.0, [230.0, 70.0], 0.02, 0.035, 0.45);
            mix.noise(0.0, 420.0, 0.8, 0.030, 0.9);
            // Many small cracks, most of them early. Small speakers play little below 200 Hz,
            // so these carry the sound and not the thump.
            for index in 0..18 {
                let share = index as f32 / 18.0;
                let start = 0.16 * share.powf(1.6) + 0.006 * mix.random.share();
                let pitch = 700.0 + 3300.0 * mix.random.share().powi(2);
                let fade = 0.004 + 0.009 * mix.random.share();
                let volume = (1.0 - share * 0.6) * (0.8 + 1.8 * mix.random.share());
                mix.noise(start, pitch, 1.6, fade, volume);
            }
            mix.finish(1.8, 0.95)
        }
        Sound::Chew => {
            let mut mix = Mix::new(0.14);
            mix.noise(0.0, 260.0, 0.8, 0.03, 0.8);
            for index in 0..7 {
                let start = 0.010 * index as f32 + 0.006 * mix.random.share();
                let pitch = 500.0 + 1200.0 * mix.random.share();
                mix.noise(start, pitch, 1.6, 0.007, 0.6);
            }
            mix.finish(1.3, 0.5)
        }
        Sound::Gulp => {
            let mut mix = Mix::new(0.36);
            // The throat closes, then opens with a bubble.
            mix.tone(0.0, [420.0, 95.0], 0.045, 0.075, 1.0);
            mix.noise(0.0, 350.0, 1.0, 0.04, 0.35);
            mix.tone(0.13, [150.0, 620.0], 0.07, 0.05, 0.9);
            mix.finish(1.2, 0.85)
        }
        Sound::Bone => {
            let mut mix = Mix::new(0.32);
            // Small dry clicks like wood.
            for (start, pitch) in [(0.0, 1750.0), (0.08, 2250.0), (0.19, 1500.0)] {
                mix.tone(start, [pitch, pitch], 1.0, 0.014, 0.8);
                mix.tone(start, [pitch * 2.6, pitch * 2.6], 1.0, 0.006, 0.35);
            }
            mix.finish(1.2, 0.35)
        }
        Sound::Burp => {
            let mut mix = Mix::new(0.62);
            // Rough pulses through a throat that opens and closes.
            let [mut low, mut high] = [Band::new(330.0, 2.0), Band::new(760.0, 2.5)];
            let mut phase = 0.0f32;
            let mut wobble = 0.0;
            mix.add(0.0, |time, random| {
                wobble += (random.share() * 2.0 - 1.0 - wobble) * 0.004;
                let pitch = 96.0 - 38.0 * time / 0.6 + wobble * 420.0;
                phase = (phase + pitch / RATE as f32) % 1.0;
                let pulse = (1.0 - phase * 2.0) * (0.8 + 0.4 * random.share());
                let swell = (time / 0.03).min(1.0) * ((0.6 - time) / 0.2).clamp(0.0, 1.0);
                (low.pass(pulse) * 2.0 + high.pass(pulse) * 1.6) * swell
            });
            mix.finish(1.6, 0.7)
        }
        Sound::Spit => {
            let mut mix = Mix::new(0.32);
            mix.noise(0.0, 1900.0, 0.8, 0.028, 1.0);
            mix.tone(0.012, [620.0, 170.0], 0.05, 0.07, 0.8);
            mix.noise(0.03, 800.0, 1.0, 0.05, 0.4);
            mix.finish(1.4, 0.8)
        }
        Sound::Clank => {
            let mut mix = Mix::new(0.55);
            // The pitches of a metal plate do not fit together.
            for (pitch, fade, volume) in [
                (523.0, 0.13, 0.7),
                (1187.0, 0.10, 0.6),
                (1911.0, 0.07, 0.5),
                (2963.0, 0.04, 0.4),
            ] {
                mix.tone(0.0, [pitch, pitch], 1.0, fade, volume);
            }
            mix.noise(0.0, 3200.0, 1.0, 0.006, 0.9);
            mix.finish(1.0, 0.7)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_clean() {
        for sound in ALL {
            let samples = make(sound);
            let peak = samples.iter().fold(0.0f32, |most, s| most.max(s.abs()));
            assert!((0.3..=1.0).contains(&peak), "{sound:?} peaks at {peak}");
            // No click at the start or the end, and no hidden offset.
            assert!(samples[0].abs() < 0.05, "{sound:?} starts with a click");
            assert!(samples[samples.len() - 1].abs() < 0.001, "{sound:?}");
            let middle = samples.iter().sum::<f32>() / samples.len() as f32;
            assert!(middle.abs() < 0.02, "{sound:?} is off by {middle}");
        }
    }

    #[test]
    fn the_crunch_is_more_crack_than_thump() {
        // Small speakers play little below 200 Hz.
        let samples = make(Sound::Crunch);
        let mut low = 0.0;
        let bass: f32 = samples
            .iter()
            .map(|sample| {
                low += (sample - low) * (TAU * 200.0 / RATE as f32);
                low * low
            })
            .sum();
        let all: f32 = samples.iter().map(|sample| sample * sample).sum();
        assert!(bass / all < 0.4, "{}", bass / all);
    }

    #[test]
    fn sounds_play_if_there_is_a_sound_card() {
        // With one, the sound must really run. It is silent here.
        let Some(mut speaker) = Speaker::new(1) else {
            return;
        };
        for _ in 0..VOICES * 2 {
            speaker.play(Sound::Gulp, 0.0, 1.0);
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        let mut state = XAUDIO2_VOICE_STATE::default();
        unsafe { speaker.voices[0].GetState(&mut state, 0) };
        assert!(state.SamplesPlayed > 0);
    }

    /// Writes all sounds to `target/sounds`: `cargo test write_sounds -- --ignored`
    #[test]
    #[ignore = "writes files"]
    fn write_sounds() {
        std::fs::create_dir_all("target/sounds").unwrap();
        for sound in ALL {
            let samples: Vec<u8> = make(sound)
                .iter()
                .flat_map(|sample| ((sample * 32767.0) as i16).to_le_bytes())
                .collect();
            let mut file = Vec::new();
            file.extend(b"RIFF");
            file.extend((36 + samples.len() as u32).to_le_bytes());
            file.extend(b"WAVEfmt ");
            file.extend(16u32.to_le_bytes());
            file.extend([1, 0, 1, 0]);
            file.extend(RATE.to_le_bytes());
            file.extend((RATE * 2).to_le_bytes());
            file.extend([2, 0, 16, 0]);
            file.extend(b"data");
            file.extend((samples.len() as u32).to_le_bytes());
            file.extend(samples);
            std::fs::write(format!("target/sounds/{sound:?}.wav"), file).unwrap();
        }
    }
}
