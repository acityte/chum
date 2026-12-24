//! The fish: one per open program. Pure math: no window, no clock, so tests can run it.

use std::cmp::Reverse;
use std::f32::consts::TAU;

use crate::bite::Prey;
use crate::programs::{Id, Program};
use crate::sprite::{Kind, Species};
use crate::swim::ease;

const MB: u64 = 1024 * 1024;

/// A fish keeps its kind until its memory is this far past the border,
/// so it does not flicker between two kinds.
const SLACK: f64 = 0.1;

/// Room for the label below a fish, in pixels of the drawing.
const LABEL: f32 = 8.0;

/// How long a warning lasts. A bite in this time forces the program to close.
const WARNED: f32 = 12.0;
/// A fish that slipped away can't be caught again this soon, so that a double click
/// never forces anything and there is time to read.
const SLIPPERY: f32 = 1.5;
/// How long the reason why a fish is not edible stays.
const REFUSED: f32 = 4.0;
/// If nothing comes of a bite for this long, let go.
const TIRED: f32 = 8.0;
const GULP: f32 = 0.18;

/// What the shark has to do with a fish.
enum Mood {
    Calm,
    /// In the mouth, while its program decides. For this long now.
    Held(f32),
    /// Its program is closed. For this long now.
    Eaten(f32),
    /// It got away, and the next bite forces its program to close.
    Loose {
        prey: Prey,
        age: f32,
    },
    /// Not edible.
    Refused(f32),
}

/// A bite that landed.
#[derive(Debug, PartialEq)]
pub enum Catch {
    /// Ask the program to close.
    Ask(Id),
    /// The player was warned: end it.
    Force(Id, Prey),
}

pub struct Fish {
    id: Id,
    name: String,
    label: String,
    /// Shown in place of the label.
    note: Option<String>,
    mood: Mood,
    /// Time left to swim fast.
    fright: f32,
    pub kind: Kind,
    pub coat: usize,
    /// The middle of the body, in pixels.
    pub at: [f32; 2],
    velocity: [f32; 2],
    /// Where it wants to go: 1 is right, -1 is left.
    side: f32,
    /// How far it has turned: 1 faces right, -1 faces left, and it passes 0 on the way.
    pub turn: f32,
    /// How far the nose points down, in radians.
    pub tilt: f32,
    /// Position in the tail beat, in radians.
    pub beat: f32,
    /// The height it likes, and the time until it picks another one.
    lane: f32,
    bored: f32,
    /// Its program closed: swim out of the picture.
    leaving: bool,
}

impl Fish {
    pub fn text(&self) -> &str {
        self.note.as_ref().unwrap_or(&self.label)
    }

    pub fn is_warning(&self) -> bool {
        matches!(self.mood, Mood::Loose { .. })
    }

    /// It has no label while the shark has it.
    pub fn is_free(&self) -> bool {
        !matches!(self.mood, Mood::Held(_) | Mood::Eaten(_))
    }

    /// Size, where 1 is normal. It gets smaller on its way down.
    pub fn zoom(&self) -> f32 {
        match self.mood {
            Mood::Eaten(time) => (1.0 - time / GULP).max(0.0),
            _ => 1.0,
        }
    }

    fn calm_down(&mut self) {
        self.mood = Mood::Calm;
        self.note = None;
    }
}

pub struct Tank {
    /// Big ones first, so small ones swim in front of them.
    pub fish: Vec<Fish>,
    /// The newest warning, in full.
    warning: Option<(Id, String)>,
    /// Closed a moment ago. A list made just before that may still have them.
    eaten: Vec<(Id, f32)>,
    species: Vec<Species>,
    size: [f32; 2],
    scale: f32,
    random: Random,
}

impl Tank {
    /// `scale` is the number of screen pixels per pixel of a drawing.
    pub fn new(species: Vec<Species>, size: [f32; 2], scale: f32, seed: u64) -> Self {
        Self {
            fish: Vec::new(),
            warning: None,
            eaten: Vec::new(),
            species,
            size,
            scale,
            random: Random(seed | 1),
        }
    }

    /// Takes over the newest list of open programs.
    pub fn update(&mut self, programs: &[Program]) {
        for fish in &mut self.fish {
            // A program in the tray has no window but can still be bitten.
            fish.leaving = matches!(fish.mood, Mood::Calm | Mood::Refused(_))
                && !programs.iter().any(|program| program.id == fish.id);
        }
        for program in programs {
            if self.eaten.iter().any(|(id, _)| *id == program.id) {
                continue;
            }
            let label = label(program);
            match self.fish.iter_mut().find(|fish| fish.id == program.id) {
                Some(fish) => {
                    fish.kind = kind(program.memory, Some(fish.kind));
                    fish.label = label;
                }
                None => self.add(program, label),
            }
        }
        self.fish.sort_by_key(|fish| Reverse(fish.kind));
    }

    fn add(&mut self, program: &Program, label: String) {
        let kind = kind(program.memory, None);
        let side = if self.random.share() < 0.5 { 1.0 } else { -1.0 };
        // Outside the picture, and not all in one line.
        let outside = self.half(kind)[0].max(self.label_half(&label))
            + self.random.share() * self.size[0] * 0.15;
        let x = if side > 0.0 {
            -outside
        } else {
            self.size[0] + outside
        };
        let y = self.free_lane(kind);
        self.fish.push(Fish {
            id: program.id,
            name: short(&program.name),
            label,
            note: None,
            mood: Mood::Calm,
            fright: 0.0,
            kind,
            coat: coat(&program.name, self.species[kind as usize].coats),
            at: [x, y],
            velocity: [side * self.speed(kind), 0.0],
            side,
            turn: side,
            tilt: 0.0,
            beat: self.random.share() * TAU,
            lane: y,
            bored: 4.0 + self.random.share() * 10.0,
            leaving: false,
        });
    }

    /// Closes the mouth at this place. Small fish first: they are in front.
    pub fn catch(&mut self, mouth: [f32; 2]) -> Option<Catch> {
        if self
            .fish
            .iter()
            .any(|fish| matches!(fish.mood, Mood::Held(_)))
        {
            return None;
        }
        let slack = 3.0 * self.scale;
        let hit = self.fish.iter().rposition(|fish| {
            let half = self.half(fish.kind);
            let near = |axis: usize| (fish.at[axis] - mouth[axis]).abs() <= half[axis] + slack;
            let ready = match fish.mood {
                Mood::Loose { age, .. } => age >= SLIPPERY,
                Mood::Held(_) | Mood::Eaten(_) => false,
                _ => true,
            };
            ready && !fish.leaving && near(0) && near(1)
        })?;
        let fish = &mut self.fish[hit];
        let before = std::mem::replace(&mut fish.mood, Mood::Held(0.0));
        fish.note = None;
        fish.fright = 0.0;
        self.drop_warning(self.fish[hit].id);
        let id = self.fish[hit].id;
        Some(match before {
            Mood::Loose { prey, .. } => Catch::Force(id, prey),
            _ => Catch::Ask(id),
        })
    }

    /// The program of this fish closed.
    pub fn eat(&mut self, id: Id) {
        self.eaten.push((id, 6.0));
        self.drop_warning(id);
        if let Some(fish) = self.fish.iter_mut().find(|fish| fish.id == id) {
            if matches!(fish.mood, Mood::Held(_)) {
                fish.mood = Mood::Eaten(0.0);
            } else {
                // It closed late, after it got away.
                fish.calm_down();
                fish.leaving = true;
            }
        }
    }

    /// Its program can't be bitten. Shows why.
    pub fn refuse(&mut self, id: Id, reason: &str) {
        self.drop_warning(id);
        if let Some(fish) = self.fish.iter_mut().find(|fish| fish.id == id) {
            fish.mood = Mood::Refused(0.0);
            fish.note = Some(format!("{} {reason}", fish.name));
            fish.fright = 1.0;
        }
    }

    /// Its program did not close. From now on a bite ends it.
    pub fn escape(&mut self, id: Id, prey: Prey, hidden: bool) {
        let Some(fish) = self.fish.iter_mut().find(|fish| fish.id == id) else {
            return;
        };
        if !matches!(fish.mood, Mood::Held(_)) {
            return;
        }
        let what = if hidden {
            "still runs in the background"
        } else {
            "is still open and may be asking to save (Esc to look)"
        };
        let warning = format!(
            "{} {what}. Bite again to force it closed: unsaved work is lost.",
            fish.name
        );
        fish.note = Some(format!("{}  bite again to force", fish.name));
        fish.mood = Mood::Loose { prey, age: 0.0 };
        fish.fright = 1.0;
        self.warning = Some((id, warning));
    }

    /// Lets go of a fish without a warning.
    pub fn release(&mut self, id: Id) {
        self.drop_warning(id);
        if let Some(fish) = self.fish.iter_mut().find(|fish| fish.id == id) {
            fish.calm_down();
        }
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning.as_ref().map(|(_, text)| text.as_str())
    }

    fn drop_warning(&mut self, id: Id) {
        self.warning.take_if(|(warned, _)| *warned == id);
    }

    /// Lets the moods pass.
    fn feel(&mut self, seconds: f32) {
        self.eaten.retain_mut(|(_, left)| {
            *left -= seconds;
            *left > 0.0
        });
        let mut calm = Vec::new();
        for fish in &mut self.fish {
            fish.fright = (fish.fright - seconds).max(0.0);
            let (time, most) = match &mut fish.mood {
                Mood::Calm | Mood::Eaten(_) => continue,
                Mood::Held(time) => (time, TIRED),
                Mood::Loose { age, .. } => (age, WARNED),
                Mood::Refused(time) => (time, REFUSED),
            };
            *time += seconds;
            if *time > most {
                calm.push(fish.id);
            }
        }
        for id in calm {
            self.release(id);
        }
    }

    /// `mouth` is where the shark has a fish it caught.
    pub fn step(&mut self, seconds: f32, mouth: [f32; 2]) {
        self.feel(seconds);
        let width = self.size[0];
        let pushes = self.pushes();
        for (index, push) in pushes.into_iter().enumerate() {
            let kind = self.fish[index].kind;
            let half = self.reach(&self.fish[index]);
            let speed = self.speed(kind);
            let beats = self.species[kind as usize].beats;
            let [top, bottom] = self.lanes(kind);
            // A new plan, in case this fish wants one now.
            let mut plan = None;
            if self.fish[index].bored <= 0.0 {
                let turns = self.random.share() < 0.3;
                let bored = 5.0 + self.random.share() * 10.0;
                plan = Some((self.free_lane(kind), bored, turns));
            }

            let fish = &mut self.fish[index];
            if !fish.is_free() {
                for (axis, mouth) in mouth.into_iter().enumerate() {
                    fish.at[axis] += (mouth - fish.at[axis]) * ease(30.0, seconds);
                }
                fish.beat = (fish.beat + 40.0 * seconds) % TAU;
                fish.tilt = 0.25 * fish.beat.sin();
                fish.velocity = [0.0; 2];
                if let Mood::Eaten(time) = &mut fish.mood {
                    *time += seconds;
                }
                continue;
            }
            fish.bored -= seconds;
            if let Some((lane, bored, turns)) = plan {
                fish.lane = lane;
                fish.bored = bored;
                if turns {
                    fish.side = -fish.side;
                }
            }
            if fish.leaving {
                // The short way out.
                fish.side = if fish.at[0] < width / 2.0 { -1.0 } else { 1.0 };
            } else if fish.at[0] < half {
                fish.side = 1.0;
            } else if fish.at[0] > width - half {
                fish.side = -1.0;
            }

            let hurry = if fish.leaving || fish.fright > 0.0 {
                8.0
            } else {
                1.0
            };
            let climb = ((fish.lane - fish.at[1]) * 0.5 + push).clamp(-0.4 * speed, 0.4 * speed);
            let goal = [fish.side * speed * hurry, climb];
            for (axis, goal) in goal.into_iter().enumerate() {
                fish.velocity[axis] += (goal - fish.velocity[axis]) * ease(1.5 * hurry, seconds);
                fish.at[axis] += fish.velocity[axis] * seconds;
            }
            fish.at[1] = fish.at[1].clamp(top, bottom);

            fish.turn += (fish.side - fish.turn) * ease(4.0 * hurry, seconds);
            let tilt = (fish.velocity[1] / speed).clamp(-0.3, 0.3);
            fish.tilt += (tilt - fish.tilt) * ease(3.0, seconds);
            fish.beat = (fish.beat + beats * hurry.min(3.0) * seconds) % TAU;
        }

        let mut fish = std::mem::take(&mut self.fish);
        fish.retain(|fish| {
            let half = self.reach(fish);
            let gone = matches!(fish.mood, Mood::Eaten(time) if time > GULP);
            !gone && (!fish.leaving || (-half..=width + half).contains(&fish.at[0]))
        });
        self.fish = fish;
    }

    /// Up and down speeds that keep fish and their labels from covering each other.
    fn pushes(&self) -> Vec<f32> {
        let mut pushes = vec![0.0; self.fish.len()];
        for (a, one) in self.fish.iter().enumerate() {
            for (b, other) in self.fish.iter().enumerate().skip(a + 1) {
                if !one.is_free() || !other.is_free() {
                    continue;
                }
                let [one_half, other_half] = [self.half(one.kind), self.half(other.kind)];
                let across = self.reach(one) + self.reach(other) - (one.at[0] - other.at[0]).abs();
                let gap = one.at[1] - other.at[1];
                let down = one_half[1] + other_half[1] + LABEL * self.scale - gap.abs();
                if across > 0.0 && down > 0.0 {
                    let push = if gap < 0.0 { -down } else { down };
                    pushes[a] += push;
                    pushes[b] -= push;
                }
            }
        }
        pushes
    }

    /// About half the width of a label. The letters are 3 pixels of the drawing high.
    fn label_half(&self, label: &str) -> f32 {
        (label.chars().count() as f32 * 0.83 + 2.0) * self.scale
    }

    /// How far a fish and its label reach to each side.
    fn reach(&self, fish: &Fish) -> f32 {
        self.half(fish.kind)[0].max(self.label_half(fish.text()))
    }

    /// The highest and lowest place for the middle of a fish.
    fn lanes(&self, kind: Kind) -> [f32; 2] {
        let half = self.half(kind)[1];
        let top = half + 2.0 * self.scale;
        let bottom = self.size[1] - half - LABEL * self.scale;
        [top, bottom.max(top)]
    }

    /// A height with few fish around it.
    fn free_lane(&mut self, kind: Kind) -> f32 {
        let [top, bottom] = self.lanes(kind);
        let tries = [(); 5].map(|()| top + self.random.share() * (bottom - top));
        let room = |y: f32| {
            self.fish
                .iter()
                .map(|fish| (fish.lane - y).abs() - self.half(fish.kind)[1])
                .fold(f32::MAX, f32::min)
        };
        tries
            .into_iter()
            .max_by(|one, other| room(*one).total_cmp(&room(*other)))
            .unwrap_or(top)
    }

    /// Half the width and height of a fish on the screen.
    fn half(&self, kind: Kind) -> [f32; 2] {
        self.species[kind as usize]
            .size
            .map(|side| side * self.scale / 2.0)
    }

    /// Pixels per second.
    fn speed(&self, kind: Kind) -> f32 {
        self.species[kind as usize].speed * self.scale
    }

    /// Where the middle of the label of a fish is.
    pub fn label_place(&self, fish: &Fish) -> [f32; 2] {
        let drop = self.half(fish.kind)[1] + LABEL / 2.0 * self.scale;
        [fish.at[0], fish.at[1] + drop]
    }
}

/// The kind of fish for this much memory. `now` is what it is already, if anything.
fn kind(memory: u64, now: Option<Kind>) -> Kind {
    const BORDERS: [(u64, Kind); 5] = [
        (100, Kind::Minnow),
        (250, Kind::Reef),
        (500, Kind::Snapper),
        (1024, Kind::Tuna),
        (2048, Kind::Grouper),
    ];
    let plain = |memory: f64| {
        BORDERS
            .into_iter()
            .find(|(border, _)| memory < (border * MB) as f64)
            .map_or(Kind::Whale, |(_, kind)| kind)
    };
    let memory = memory as f64;
    match now {
        Some(now) => now.clamp(plain(memory * (1.0 - SLACK)), plain(memory / (1.0 - SLACK))),
        None => plain(memory),
    }
}

/// The color of a program. The same name always gets the same one.
fn coat(name: &str, coats: usize) -> usize {
    let sum = name.bytes().fold(0xcbf29ce484222325u64, |sum, letter| {
        (sum ^ letter as u64).wrapping_mul(0x100000001b3)
    });
    (sum >> 32) as usize % coats
}

/// A name that fits in a label.
fn short(name: &str) -> String {
    const LONGEST: usize = 28;
    let mut name = name.to_owned();
    if name.chars().count() > LONGEST {
        name = name.chars().take(LONGEST - 1).collect();
        name.truncate(name.trim_end().len());
        name.push('…');
    }
    name
}

fn label(program: &Program) -> String {
    let name = short(&program.name);
    let megabytes = program.memory as f64 / MB as f64;
    if program.memory == 0 {
        name
    } else if megabytes < 999.5 {
        format!("{name}  {megabytes:.0} MB")
    } else {
        format!("{name}  {:.1} GB", megabytes / 1024.0)
    }
}

/// A small random number generator (xorshift). Good enough for fish.
struct Random(u64);

impl Random {
    /// A number from 0 up to 1.
    fn share(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [f32; 2] = [2560.0, 1440.0];

    fn program(number: u32, name: &str, megabytes: u64) -> Program {
        Program {
            id: Id {
                process: number,
                started: 1,
            },
            name: name.into(),
            memory: megabytes * MB,
        }
    }

    fn tank() -> Tank {
        Tank::new(crate::sprite::species(), SIZE, 5.0, 42)
    }

    fn swim(tank: &mut Tank, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            tank.step(1.0 / 60.0, [0.0; 2]);
        }
    }

    #[test]
    fn fish_swim_in_and_stay_in_the_picture() {
        let mut tank = tank();
        let programs: Vec<Program> = (0..15)
            .map(|number| program(number, &format!("Program {number}"), 40 << (number % 7)))
            .collect();
        tank.update(&programs);
        for fish in &tank.fish {
            let half = tank.half(fish.kind)[0];
            assert!(fish.at[0] <= -half || fish.at[0] >= SIZE[0] + half);
        }
        swim(&mut tank, 40.0);
        for _ in 0..600 {
            swim(&mut tank, 0.5);
            for fish in &tank.fish {
                assert!((0.0..=SIZE[0]).contains(&fish.at[0]), "{:?}", fish.at);
                let [top, bottom] = tank.lanes(fish.kind);
                assert!((top..=bottom).contains(&fish.at[1]), "{:?}", fish.at);
            }
        }
        assert_eq!(tank.fish.len(), 15);
    }

    #[test]
    fn a_closed_program_swims_away_and_a_new_one_comes() {
        let mut tank = tank();
        tank.update(&[program(1, "One", 300), program(2, "Two", 3000)]);
        swim(&mut tank, 30.0);
        tank.update(&[program(2, "Two", 3000), program(3, "Three", 50)]);
        assert_eq!(tank.fish.len(), 3, "it is still on its way out");
        swim(&mut tank, 12.0);
        let left: Vec<u32> = tank.fish.iter().map(|fish| fish.id.process).collect();
        assert_eq!(left, [2, 3]);
    }

    #[test]
    fn a_screen_smaller_than_a_whale_is_no_problem() {
        let mut tank = Tank::new(crate::sprite::species(), [300.0, 100.0], 5.0, 7);
        tank.update(&[program(1, "Big", 9000), program(2, "Small", 1)]);
        swim(&mut tank, 60.0);
        assert!(tank.fish.iter().all(|fish| fish.at[0].is_finite()));
    }

    #[test]
    fn labels_wider_than_their_fish_move_apart() {
        let mut tank = tank();
        tank.update(&[
            program(1, "Windows Terminal Host", 30),
            program(2, "Another long name", 40),
        ]);
        // Side by side: the fish do not touch, but the labels do.
        for (fish, x) in tank.fish.iter_mut().zip([1200.0, 1320.0]) {
            fish.at = [x, 700.0];
            fish.lane = 700.0;
            fish.velocity = [0.0, 0.0];
            fish.bored = 100.0;
        }
        tank.fish[1].at[1] = 701.0;
        tank.fish[1].side = tank.fish[0].side;
        swim(&mut tank, 5.0);
        let apart = (tank.fish[0].at[1] - tank.fish[1].at[1]).abs();
        assert!(apart > 25.0, "{apart}");
    }

    #[test]
    fn a_long_label_comes_and_goes_out_of_sight() {
        let mut tank = tank();
        tank.update(&[program(1, "Windows Terminal Host", 30)]);
        let reach = tank.reach(&tank.fish[0]);
        assert!(reach > 100.0);
        assert!(tank.fish[0].at[0] <= -reach || tank.fish[0].at[0] >= SIZE[0] + reach);
        swim(&mut tank, 40.0);
        for _ in 0..6000 {
            tank.step(1.0 / 60.0, [0.0; 2]);
            let x = tank.fish[0].at[0];
            assert!(x > reach * 0.4 && x < SIZE[0] - reach * 0.4, "{x}");
        }
        tank.update(&[]);
        let mut last = 0.0;
        while let Some(fish) = tank.fish.first() {
            last = fish.at[0];
            tank.step(1.0 / 60.0, [0.0; 2]);
        }
        assert!(
            last < -reach * 0.9 || last > SIZE[0] + reach * 0.9,
            "{last}"
        );
    }

    /// One calm fish in the middle of the screen.
    fn one_fish() -> (Tank, Id) {
        let mut tank = tank();
        tank.update(&[program(1, "One", 300)]);
        tank.fish[0].at = [1000.0, 700.0];
        let id = tank.fish[0].id;
        (tank, id)
    }

    fn prey() -> Prey {
        Prey::default()
    }

    #[test]
    fn a_bite_needs_a_fish_at_the_mouth_and_holds_one() {
        let (mut tank, id) = one_fish();
        assert_eq!(tank.catch([1000.0, 300.0]), None);
        assert_eq!(tank.catch([1010.0, 700.0]), Some(Catch::Ask(id)));
        assert_eq!(tank.catch([1010.0, 700.0]), None, "the mouth is full");
        for _ in 0..60 {
            tank.step(1.0 / 60.0, [400.0, 400.0]);
        }
        assert!(
            (tank.fish[0].at[0] - 400.0).abs() < 1.0,
            "goes where the shark goes"
        );
    }

    #[test]
    fn an_eaten_fish_is_gone_and_an_old_list_does_not_bring_it_back() {
        let (mut tank, id) = one_fish();
        tank.catch([1000.0, 700.0]);
        tank.eat(id);
        swim(&mut tank, 0.5);
        assert!(tank.fish.is_empty());
        tank.update(&[program(1, "One", 300)]);
        assert!(tank.fish.is_empty());
    }

    #[test]
    fn force_needs_an_escape_a_pause_and_a_second_bite() {
        let (mut tank, id) = one_fish();
        tank.catch([1000.0, 700.0]);
        tank.escape(id, prey(), false);
        assert!(tank.warning().unwrap().contains("unsaved work is lost"));
        assert!(tank.fish[0].is_warning());
        let at = tank.fish[0].at;
        assert_eq!(tank.catch(at), None, "a double click does nothing");
        swim(&mut tank, SLIPPERY + 0.1);
        let at = tank.fish[0].at;
        assert_eq!(tank.catch(at), Some(Catch::Force(id, prey())));
        assert_eq!(tank.warning(), None);
    }

    #[test]
    fn a_warning_passes_and_the_next_bite_is_polite_again() {
        let (mut tank, id) = one_fish();
        tank.catch([1000.0, 700.0]);
        tank.escape(id, prey(), true);
        tank.update(&[]);
        swim(&mut tank, 5.0);
        assert_eq!(tank.fish.len(), 1, "in the tray, but still here");
        tank.update(&[program(1, "One", 300)]);
        swim(&mut tank, WARNED);
        assert_eq!(tank.warning(), None);
        let at = tank.fish[0].at;
        assert_eq!(tank.catch(at), Some(Catch::Ask(id)));
    }

    #[test]
    fn a_fish_that_is_not_edible_says_why() {
        let (mut tank, id) = one_fish();
        tank.catch([1000.0, 700.0]);
        tank.refuse(id, "is part of Windows");
        assert_eq!(tank.fish[0].text(), "One is part of Windows");
        swim(&mut tank, REFUSED + 0.1);
        assert_eq!(tank.fish[0].text(), "One  300 MB");
        let at = tank.fish[0].at;
        assert_eq!(tank.catch(at), Some(Catch::Ask(id)));
    }

    #[test]
    fn a_bite_without_an_answer_lets_go() {
        let (mut tank, _) = one_fish();
        tank.catch([1000.0, 700.0]);
        swim(&mut tank, TIRED + 0.1);
        assert!(tank.fish[0].is_free());
        assert_eq!(tank.warning(), None);
    }

    #[test]
    fn late_news_does_not_warn_about_a_free_fish() {
        let (mut tank, id) = one_fish();
        tank.escape(id, prey(), false);
        assert_eq!(tank.warning(), None);
        assert!(!tank.fish[0].is_warning());
    }

    #[test]
    fn memory_decides_the_kind() {
        for (megabytes, expected) in [
            (0, Kind::Minnow),
            (99, Kind::Minnow),
            (100, Kind::Reef),
            (499, Kind::Snapper),
            (600, Kind::Tuna),
            (1500, Kind::Grouper),
            (2048, Kind::Whale),
            (90000, Kind::Whale),
        ] {
            assert_eq!(kind(megabytes * MB, None), expected, "{megabytes} MB");
        }
    }

    #[test]
    fn a_fish_near_a_border_does_not_flicker() {
        let mut now = kind(490 * MB, None);
        for megabytes in [505, 495, 530, 470, 510] {
            now = kind(megabytes * MB, Some(now));
            assert_eq!(now, Kind::Snapper, "{megabytes} MB");
        }
        now = kind(600 * MB, Some(now));
        assert_eq!(now, Kind::Tuna);
        assert_eq!(kind(480 * MB, Some(now)), Kind::Tuna);
        assert_eq!(kind(30 * MB, Some(now)), Kind::Minnow);
    }

    #[test]
    fn labels() {
        assert_eq!(label(&program(1, "Zed", 224)), "Zed  224 MB");
        assert_eq!(label(&program(1, "Firefox", 2970)), "Firefox  2.9 GB");
        assert_eq!(label(&program(1, "Secret", 0)), "Secret");
        let long = label(&program(1, "A very long name that goes on – and on", 5));
        assert_eq!(long, "A very long name that goes…  5 MB");
    }

    #[test]
    fn colors_are_stable_and_varied() {
        let coats: std::collections::HashSet<usize> = ["Firefox", "Zed", "Steam", "Discord"]
            .into_iter()
            .map(|name| coat(name, 7))
            .collect();
        assert!(coats.len() > 1);
        assert_eq!(coat("Firefox", 7), coat("Firefox", 7));
    }
}
