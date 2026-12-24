//! The fish: one per open program. Pure math: no window, no clock, so tests can run it.

use std::cmp::Reverse;
use std::f32::consts::{PI, TAU};

use crate::bite::Prey;
use crate::programs::{Id, Program};
use crate::score::amount;
use crate::sprite::{self, Kind, Shape, Species};
use crate::swim::ease;

const MB: u64 = 1024 * 1024;

/// A fish keeps its kind until its memory is this far past the border,
/// so it does not flicker between two kinds.
const SLACK: f64 = 0.1;

/// Room for the label below a fish, in pixels of the drawing.
const LABEL: f32 = 8.0;

/// How long a warning lasts. A bite in this time forces the program to close.
const WARNED: f32 = 12.0;
/// A fish that was spat out can't be caught again this soon, so that a double click
/// never forces anything and there is time to read.
const SLIPPERY: f32 = 1.5;
/// How long the reason why a fish is not edible stays.
const REFUSED: f32 = 4.0;
/// How long a fish that was spat out tumbles.
const TUMBLE: f32 = 0.7;
/// If it is still not known after this long what became of an eaten fish, forget it.
const REMEMBER: f32 = 14.0;
/// A list of programs can be this old. Until then an eaten fish is not new.
const STALE: f32 = 6.0;

/// What the shark has to do with a fish.
enum Mood {
    Calm,
    /// In the mouth. Bites done, bites needed, and the end where it began.
    Held {
        bites: u8,
        needed: u8,
        nose: bool,
    },
    /// It was spat out, and the next bite forces its program to close.
    Loose {
        prey: Prey,
        age: f32,
    },
    /// Not edible.
    Refused(f32),
}

/// A fish in the belly.
struct Eaten {
    fish: Fish,
    age: f32,
    fate: Fate,
}

#[derive(Clone, Copy, PartialEq)]
enum Fate {
    /// Its window is gone, but the program still runs. It can come up again.
    Unknown,
    /// The program ended. The bone comes out soon.
    Closed,
    /// The bone is out.
    Done,
}

/// A meal that is over for good.
pub struct Meal {
    pub name: String,
    pub memory: u64,
    pub kind: Kind,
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
    pub name: String,
    pub memory: u64,
    label: String,
    /// Shown in place of the label.
    note: Option<String>,
    mood: Mood,
    /// Time left to tumble through the water.
    tumble: f32,
    /// Turned this far by tumbling, in radians.
    pub spin: f32,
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
    pub fn id(&self) -> Id {
        self.id
    }

    pub fn text(&self) -> &str {
        self.note.as_ref().unwrap_or(&self.label)
    }

    pub fn is_warning(&self) -> bool {
        matches!(self.mood, Mood::Loose { .. })
    }

    /// It has no label while the shark has it.
    pub fn is_free(&self) -> bool {
        !matches!(self.mood, Mood::Held { .. })
    }

    /// Nothing is left to see once it is swallowed.
    pub fn is_visible(&self) -> bool {
        !matches!(self.mood, Mood::Held { bites, needed, .. } if bites >= needed)
    }

    pub fn shape(&self) -> Shape {
        match self.mood {
            Mood::Held { bites, nose, .. } => Shape::Eaten { bites, nose },
            Mood::Loose { .. } => Shape::Marked,
            _ => Shape::Whole,
        }
    }

    /// The colors of its crumbs.
    pub fn crumbs(&self) -> [[f32; 3]; 4] {
        sprite::crumbs(self.kind, self.coat)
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
    /// Eaten a moment ago, and for how long now.
    eaten: Vec<Eaten>,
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
            random: Random::new(seed),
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
            if self.eaten.iter().any(|eaten| eaten.fish.id == program.id) {
                continue;
            }
            let label = label(program);
            match self.fish.iter_mut().find(|fish| fish.id == program.id) {
                Some(fish) => {
                    fish.kind = kind(program.memory, Some(fish.kind));
                    fish.label = label;
                    fish.memory = program.memory;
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
            memory: program.memory,
            label,
            note: None,
            mood: Mood::Calm,
            tumble: 0.0,
            spin: 0.0,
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

    /// The fish that a click here means. Small ones first: they are in front.
    pub fn pick(&self, place: [f32; 2]) -> Option<Id> {
        let hit = self.fish.iter().rfind(|fish| self.is_near(fish, place))?;
        // If it can't be bitten yet, the click must not go to a fish behind it.
        is_ready(hit).then_some(hit.id)
    }

    fn is_near(&self, fish: &Fish, place: [f32; 2]) -> bool {
        let half = self.half(fish.kind);
        let near =
            |axis: usize| (fish.at[axis] - place[axis]).abs() <= half[axis] + self.scale * 3.0;
        near(0) && near(1)
    }

    /// Where this fish is, to lunge at it.
    pub fn aim(&self, id: Id) -> Option<[f32; 2]> {
        let fish = self.fish.iter().find(|fish| fish.id == id)?;
        is_ready(fish).then_some(fish.at)
    }

    /// The fish in the mouth.
    pub fn held(&self) -> Option<&Fish> {
        self.fish.iter().find(|fish| !fish.is_free())
    }

    /// Closes the mouth on this fish if it is there, coming from this direction. Other
    /// fish on the way are safe: a bite can end a program. Also says how many bites it takes.
    pub fn catch(&mut self, id: Id, mouth: [f32; 2], angle: f32) -> Option<(Catch, u8)> {
        if self.held().is_some() {
            return None;
        }
        let hit = self.fish.iter().position(|fish| fish.id == id)?;
        if !is_ready(&self.fish[hit]) || !self.is_near(&self.fish[hit], mouth) {
            return None;
        }
        let needed = self.species[self.fish[hit].kind as usize].bites;
        let fish = &mut self.fish[hit];
        fish.turn = fish.side;
        fish.note = None;
        let mood = Mood::Held {
            bites: 1,
            needed,
            // The end that is closer to the shark goes first.
            nose: (angle.cos() > 0.0) != (fish.turn > 0.0),
        };
        let before = std::mem::replace(&mut fish.mood, mood);
        let id = fish.id;
        self.drop_warning(id);
        let catch = match before {
            Mood::Loose { prey, .. } => Catch::Force(id, prey),
            _ => Catch::Ask(id),
        };
        Some((catch, needed))
    }

    /// The teeth go through the fish in the mouth again.
    pub fn chomp(&mut self) {
        for fish in &mut self.fish {
            if let Mood::Held { bites, .. } = &mut fish.mood {
                *bites += 1;
            }
        }
    }

    /// The window of the fish in the mouth is gone: down it goes. `closed` says that
    /// its program ended too.
    pub fn swallow(&mut self, closed: bool) {
        if let Some(index) = self.fish.iter().position(|fish| !fish.is_free()) {
            let mut fish = self.fish.remove(index);
            fish.calm_down();
            self.eaten.push(Eaten {
                fish,
                age: 0.0,
                fate: if closed { Fate::Closed } else { Fate::Unknown },
            });
        }
    }

    /// The program of this fish ended.
    pub fn close(&mut self, id: Id) {
        match self.eaten.iter_mut().find(|eaten| eaten.fish.id == id) {
            Some(eaten) if eaten.fate == Fate::Unknown => eaten.fate = Fate::Closed,
            Some(_) => {}
            None => self.leave(id),
        }
    }

    /// Is this fish in the belly?
    pub fn is_eaten(&self, id: Id) -> bool {
        self.eaten
            .iter()
            .any(|eaten| eaten.fish.id == id && eaten.fate != Fate::Done)
    }

    /// How full the belly is, from 0 to 1.
    pub fn belly(&self) -> f32 {
        let full = self.eaten.iter().filter(|eaten| eaten.fate != Fate::Done);
        full.map(|eaten| 0.25 + 0.75 * eaten.fish.kind.heft())
            .sum::<f32>()
            .min(1.0)
    }

    /// A meal whose bone comes out now. Only for programs that really ended.
    pub fn digest(&mut self) -> Option<Meal> {
        let ready = |eaten: &&mut Eaten| {
            eaten.fate == Fate::Closed && eaten.age > 0.25 + 0.9 * eaten.fish.kind.heft()
        };
        let eaten = self.eaten.iter_mut().find(ready)?;
        eaten.fate = Fate::Done;
        // From now on it only keeps old lists from bringing the fish back.
        eaten.age = 0.0;
        Some(Meal {
            name: eaten.fish.name.clone(),
            memory: eaten.fish.memory,
            kind: eaten.fish.kind,
        })
    }

    /// Its program is still there: the fish comes up and is in the mouth again.
    pub fn cough(&mut self, id: Id) -> bool {
        let Some(index) = self.eaten.iter().position(|eaten| eaten.fish.id == id) else {
            return false;
        };
        let mut fish = self.eaten.remove(index).fish;
        fish.mood = Mood::Held {
            bites: 1,
            needed: 1,
            nose: false,
        };
        self.fish.push(fish);
        self.fish.sort_by_key(|fish| Reverse(fish.kind));
        true
    }

    /// A program closed late, after its fish was spat out.
    fn leave(&mut self, id: Id) {
        self.drop_warning(id);
        if let Some(fish) = self.fish.iter_mut().find(|fish| fish.id == id) {
            fish.calm_down();
            fish.leaving = true;
        }
    }

    /// Out of the mouth, in this direction.
    pub fn spit(&mut self, mouth: [f32; 2], angle: f32) {
        let scale = self.scale;
        for fish in self.fish.iter_mut().filter(|fish| !fish.is_free()) {
            fish.mood = Mood::Calm;
            fish.at = mouth;
            fish.velocity = [angle.cos() * scale * 95.0, angle.sin() * scale * 95.0];
            fish.side = angle.cos().signum();
            fish.tumble = TUMBLE;
            fish.tilt = 0.0;
            fish.bored = 6.0;
        }
    }

    /// Its program can't be bitten. Shows why.
    pub fn refuse(&mut self, id: Id, reason: &str) {
        if let Some(fish) = self.fish.iter_mut().find(|fish| fish.id == id) {
            fish.mood = Mood::Refused(0.0);
            fish.note = Some(format!("{} {reason}", fish.name));
        }
    }

    /// Its program did not close. From now on a bite ends it.
    pub fn warn(&mut self, id: Id, prey: Prey, hidden: bool) {
        let Some(fish) = self.fish.iter_mut().find(|fish| fish.id == id) else {
            return;
        };
        let what = if hidden {
            "closed its window but still runs in the background"
        } else {
            "is still open and may be asking to save (Esc to look)"
        };
        let warning = format!(
            "{} {what}. Bite again to force it closed: unsaved work is lost.",
            fish.name
        );
        fish.note = Some(format!("{}  bite again to force", fish.name));
        fish.mood = Mood::Loose { prey, age: 0.0 };
        fish.leaving = false;
        self.warning = Some((id, warning));
    }

    /// Lets go of a fish without a warning.
    pub fn release(&mut self, id: Id) {
        self.drop_warning(id);
        if let Some(fish) = self.fish.iter_mut().find(|fish| fish.id == id) {
            fish.calm_down();
        }
    }

    /// After a pause nobody remembers the warning, so the next bite is polite again.
    pub fn forget_warnings(&mut self) {
        let warned = self.fish.iter().filter(|fish| fish.is_warning());
        for id in warned.map(|fish| fish.id).collect::<Vec<_>>() {
            self.release(id);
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
        self.eaten.retain_mut(|eaten| {
            eaten.age += seconds;
            let most = if eaten.fate == Fate::Done {
                STALE
            } else {
                REMEMBER
            };
            eaten.age < most
        });
        let mut calm = Vec::new();
        for fish in &mut self.fish {
            let (time, most) = match &mut fish.mood {
                Mood::Calm | Mood::Held { .. } => continue,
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

    /// `mouth` and `angle` are where the shark has a fish it caught.
    pub fn step(&mut self, seconds: f32, mouth: [f32; 2], angle: f32) {
        self.feel(seconds);
        let width = self.size[0];
        let pushes = self.pushes();
        for (index, push) in pushes.into_iter().enumerate() {
            let kind = self.fish[index].kind;
            let half = self.reach(&self.fish[index]);
            let speed = self.speed(kind);
            let long = self.half(kind)[0] * 2.0;
            let scale = self.scale;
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
            if let Mood::Held {
                bites,
                needed,
                nose,
            } = fish.mood
            {
                // When the shark turns around, the rest of the fish turns with it. Straight
                // up or down it stays as it is, so it does not flicker.
                if angle.cos().abs() > 0.1 {
                    fish.turn = if (angle.cos() > 0.0) != nose {
                        1.0
                    } else {
                        -1.0
                    };
                    fish.side = fish.turn;
                }
                let right = (fish.turn > 0.0) != nose;
                // What is left lies in line with the shark, and its open end is in the mouth.
                let gone = long * bites as f32 / needed as f32;
                let ahead = long / 2.0 - gone - 2.0 * scale;
                let goal = [
                    mouth[0] + angle.cos() * ahead,
                    mouth[1] + angle.sin() * ahead,
                ];
                for (at, goal) in fish.at.iter_mut().zip(goal) {
                    *at += (goal - *at) * ease(40.0, seconds);
                }
                // The same line, but never upside down.
                let line = if right {
                    angle
                } else {
                    angle - PI * angle.signum()
                };
                fish.tilt += (line * fish.turn - fish.tilt) * ease(40.0, seconds);
                fish.beat = (fish.beat + 30.0 * seconds) % TAU;
                fish.spin = 0.0;
                continue;
            }
            if fish.tumble > 0.0 {
                fish.tumble = (fish.tumble - seconds).max(0.0);
                for axis in 0..2 {
                    fish.velocity[axis] *= (-5.0 * seconds).exp();
                    fish.at[axis] += fish.velocity[axis] * seconds;
                }
                fish.at[0] = fish.at[0].clamp(0.0, width);
                fish.at[1] = fish.at[1].clamp(top, bottom);
                fish.lane = fish.at[1];
                // Around once, fast at first.
                let left = fish.tumble / TUMBLE;
                fish.spin = -fish.side * TAU * left * left;
                fish.turn = fish.side;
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

            let hurry = if fish.leaving { 8.0 } else { 1.0 };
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
            !fish.leaving || (-half..=width + half).contains(&fish.at[0])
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
/// Can it be bitten right now?
fn is_ready(fish: &Fish) -> bool {
    !fish.leaving
        && match fish.mood {
            Mood::Loose { age, .. } => age >= SLIPPERY,
            _ => fish.is_free() && fish.tumble <= 0.0,
        }
}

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
    if program.memory == 0 {
        name
    } else {
        format!("{name}  {}", amount(program.memory as f64))
    }
}

/// A small random number generator (xorshift). Good enough for fish.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    /// A number from 0 up to 1.
    pub fn share(&mut self) -> f32 {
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
            tank.step(1.0 / 60.0, [0.0; 2], 0.0);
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
            tank.step(1.0 / 60.0, [0.0; 2], 0.0);
            let x = tank.fish[0].at[0];
            assert!(x > reach * 0.4 && x < SIZE[0] - reach * 0.4, "{x}");
        }
        tank.update(&[]);
        let mut last = 0.0;
        while let Some(fish) = tank.fish.first() {
            last = fish.at[0];
            tank.step(1.0 / 60.0, [0.0; 2], 0.0);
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

    fn aim(tank: &Tank, place: [f32; 2]) -> Option<[f32; 2]> {
        tank.pick(place).and_then(|id| tank.aim(id))
    }

    /// Clicks here, with the mouth already in place.
    fn bite(tank: &mut Tank, place: [f32; 2], angle: f32) -> Option<(Catch, u8)> {
        tank.pick(place).and_then(|id| tank.catch(id, place, angle))
    }

    #[test]
    fn a_bite_never_gets_another_fish_than_the_clicked_one() {
        let mut tank = tank();
        tank.update(&[program(1, "Clicked", 300), program(2, "On the way", 300)]);
        tank.fish[0].at = MIDDLE;
        tank.fish[1].at = [500.0, 700.0];
        let [clicked, other] = [0, 1].map(|index| tank.fish[index].id);
        tank.warn(other, prey(), false);
        tank.feel(2.0);
        assert_eq!(tank.pick(MIDDLE), Some(clicked));
        // The mouth is still at the warned fish.
        assert_eq!(tank.catch(clicked, [500.0, 700.0], 0.0), None);
        assert!(tank.held().is_none() && tank.warning().is_some());
        assert_eq!(
            tank.catch(clicked, MIDDLE, 0.0),
            Some((Catch::Ask(clicked), 2))
        );
    }

    #[test]
    fn a_fish_that_is_not_ready_covers_the_one_behind_it() {
        let mut tank = tank();
        tank.update(&[program(1, "One", 300), program(2, "Two", 300)]);
        for fish in &mut tank.fish {
            fish.at = MIDDLE;
        }
        let front = tank.fish[1].id;
        tank.warn(front, prey(), false);
        assert_eq!(tank.pick(MIDDLE), None);
        tank.feel(2.0);
        assert_eq!(tank.pick(MIDDLE), Some(front));
    }

    #[test]
    fn after_a_pause_a_bite_is_polite_again() {
        let (mut tank, id) = one_fish();
        tank.warn(id, prey(), false);
        tank.forget_warnings();
        assert_eq!(tank.warning(), None);
        assert_eq!(bite(&mut tank, MIDDLE, 0.0), Some((Catch::Ask(id), 2)));
    }

    const MIDDLE: [f32; 2] = [1000.0, 700.0];

    /// Bites until nothing is left to see.
    fn eat_up(tank: &mut Tank, at: [f32; 2]) -> Catch {
        let (catch, needed) = bite(tank, at, 0.0).unwrap();
        for _ in 1..needed {
            assert!(tank.held().unwrap().is_visible());
            tank.chomp();
        }
        assert!(!tank.held().unwrap().is_visible());
        catch
    }

    #[test]
    fn a_bite_needs_a_fish_at_the_mouth_and_holds_one() {
        let (mut tank, id) = one_fish();
        assert_eq!(bite(&mut tank, [1000.0, 300.0], 0.0), None);
        assert_eq!(aim(&tank, [1010.0, 700.0]), Some(MIDDLE));
        assert_eq!(
            bite(&mut tank, [1010.0, 700.0], 0.0),
            Some((Catch::Ask(id), 2))
        );
        assert_eq!(
            bite(&mut tank, [1010.0, 700.0], 0.0),
            None,
            "the mouth is full"
        );
        for _ in 0..60 {
            tank.step(1.0 / 60.0, [400.0, 400.0], 0.0);
        }
        let half = tank.half(tank.fish[0].kind)[0];
        assert!(
            (tank.fish[0].at[0] - 400.0).abs() < half,
            "stays at the mouth"
        );
    }

    #[test]
    fn the_end_at_the_shark_is_eaten_first() {
        for (angle, turn, expected) in [
            (0.0, 1.0, false),
            (0.0, -1.0, true),
            (PI, 1.0, true),
            (PI, -1.0, false),
        ] {
            let (mut tank, _) = one_fish();
            tank.fish[0].side = turn;
            bite(&mut tank, MIDDLE, angle);
            let Shape::Eaten { bites: 1, nose } = tank.fish[0].shape() else {
                panic!("not eaten");
            };
            assert_eq!(nose, expected, "{angle} {turn}");
        }
    }

    #[test]
    fn the_open_end_stays_in_the_mouth_when_the_shark_turns_around() {
        for (from, to) in [(0.0, PI), (PI, 0.0), (0.0, 2.6), (3.0, -0.4)] {
            for side in [1.0, -1.0] {
                let (mut tank, _) = one_fish();
                tank.fish[0].side = side;
                bite(&mut tank, MIDDLE, from);
                for step in 0..90 {
                    let angle = if step < 30 { from } else { to };
                    tank.step(1.0 / 60.0, MIDDLE, angle);
                }
                let fish = &tank.fish[0];
                let Shape::Eaten { nose, .. } = fish.shape() else {
                    panic!("not eaten");
                };
                // Where the eaten end points to on the screen: back at the shark.
                let lean = fish.tilt * fish.turn;
                let end = fish.turn * if nose { 1.0 } else { -1.0 };
                let back = end * (lean.cos() * to.cos() + lean.sin() * to.sin());
                assert!(back < -0.98, "{from} {to} {side}: {back}");
            }
        }
    }

    #[test]
    fn an_eaten_fish_is_gone_and_an_old_list_does_not_bring_it_back() {
        let (mut tank, _) = one_fish();
        eat_up(&mut tank, MIDDLE);
        tank.swallow(true);
        assert!(tank.belly() > 0.0);
        assert!(tank.digest().is_none(), "it takes a moment");
        swim(&mut tank, 1.0);
        assert_eq!(tank.digest().unwrap().name, "One");
        assert!(tank.digest().is_none(), "one bone per fish");
        assert_eq!(tank.belly(), 0.0);
        tank.update(&[program(1, "One", 300)]);
        assert!(tank.fish.is_empty());
        // Opened again in the same process, as Store apps do.
        swim(&mut tank, STALE + 0.1);
        tank.update(&[program(1, "One", 300)]);
        assert_eq!(tank.fish.len(), 1);
    }

    #[test]
    fn no_bone_until_the_program_really_ended() {
        let (mut tank, id) = one_fish();
        eat_up(&mut tank, MIDDLE);
        tank.swallow(false);
        swim(&mut tank, 5.0);
        assert!(tank.digest().is_none());
        assert!(tank.belly() > 0.0, "the belly shows that it is not over");
        tank.close(id);
        assert!(tank.digest().is_some());
    }

    #[test]
    fn a_program_in_the_tray_comes_up_again_without_a_bone() {
        let (mut tank, id) = one_fish();
        eat_up(&mut tank, MIDDLE);
        tank.swallow(false);
        swim(&mut tank, 6.0);
        assert!(tank.is_eaten(id));
        assert!(tank.cough(id));
        tank.spit(MIDDLE, 0.0);
        tank.warn(id, prey(), true);
        assert!(tank.digest().is_none() && tank.belly() == 0.0);
        assert!(tank.warning().unwrap().contains("still runs"));
        tank.update(&[]);
        swim(&mut tank, 2.0);
        assert_eq!(tank.fish.len(), 1);
        let at = tank.fish[0].at;
        assert_eq!(eat_up(&mut tank, at), Catch::Force(id, prey()));
    }

    #[test]
    fn force_needs_a_warning_a_pause_and_a_second_bite() {
        let (mut tank, id) = one_fish();
        eat_up(&mut tank, MIDDLE);
        tank.spit(MIDDLE, 0.0);
        tank.warn(id, prey(), false);
        assert!(tank.warning().unwrap().contains("unsaved work is lost"));
        assert_eq!(tank.fish[0].shape(), Shape::Marked);
        let at = tank.fish[0].at;
        assert_eq!(
            bite(&mut tank, at, 0.0),
            None,
            "a double click does nothing"
        );
        swim(&mut tank, SLIPPERY + 0.1);
        let at = tank.fish[0].at;
        assert!((at[0] - MIDDLE[0]).abs() < 600.0, "it stays close: {at:?}");
        assert_eq!(eat_up(&mut tank, at), Catch::Force(id, prey()));
        assert_eq!(tank.warning(), None);
    }

    #[test]
    fn a_warning_passes_and_the_next_bite_is_polite_again() {
        let (mut tank, id) = one_fish();
        eat_up(&mut tank, MIDDLE);
        tank.spit(MIDDLE, 0.0);
        tank.warn(id, prey(), false);
        swim(&mut tank, WARNED + 0.1);
        assert_eq!(tank.warning(), None);
        assert_eq!(tank.fish[0].shape(), Shape::Whole);
        let at = tank.fish[0].at;
        assert_eq!(eat_up(&mut tank, at), Catch::Ask(id));
    }

    #[test]
    fn a_fish_that_is_not_edible_says_why() {
        let (mut tank, id) = one_fish();
        eat_up(&mut tank, MIDDLE);
        tank.spit(MIDDLE, 0.0);
        tank.refuse(id, "is part of Windows");
        assert_eq!(tank.fish[0].text(), "One is part of Windows");
        swim(&mut tank, REFUSED + 0.1);
        assert_eq!(tank.fish[0].text(), "One  300 MB");
    }

    #[test]
    fn a_fish_stops_tumbling_the_right_way_up() {
        let (mut tank, _) = one_fish();
        eat_up(&mut tank, MIDDLE);
        tank.spit(MIDDLE, 2.0);
        swim(&mut tank, 0.1);
        assert!(tank.fish[0].spin.abs() > 1.0);
        swim(&mut tank, TUMBLE);
        assert_eq!(tank.fish[0].spin, 0.0);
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
