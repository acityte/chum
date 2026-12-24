//! Where the fish come from: the real programs, or made-up ones for practice.
//!
//! The two never mix. `Practice` has no way to reach a real program.

use crate::bite::{Jaws, News, Prey};
use crate::programs::{Id, Program, Scanner};

pub enum Water {
    Real {
        scanner: Scanner,
        jaws: Jaws,
    },
    Practice(Practice),
    /// The same fish forever, and nobody bites.
    Demo(Option<Vec<Program>>),
}

impl Water {
    /// `only` is for tests: the one program to show and to bite.
    pub fn real(only: Option<String>) -> Self {
        Self::Real {
            scanner: Scanner::start(only.clone()),
            jaws: Jaws::new(only),
        }
    }

    pub fn practice() -> Self {
        Self::Practice(Practice::new())
    }

    pub fn demo() -> Self {
        Self::Demo(Some(list().map(|(_, program)| program).collect()))
    }

    pub fn is_demo(&self) -> bool {
        matches!(self, Self::Demo(_))
    }

    pub fn step(&mut self, seconds: f32) {
        if let Self::Practice(practice) = self {
            practice.step(seconds);
        }
    }

    /// The newest list of open programs, if there is one that was not taken yet.
    pub fn programs(&mut self) -> Option<Vec<Program>> {
        match self {
            Self::Real { scanner, .. } => scanner.take(),
            Self::Practice(practice) => practice.programs(),
            Self::Demo(list) => list.take(),
        }
    }

    pub fn ask(&mut self, id: Id) {
        match self {
            Self::Real { jaws, .. } => jaws.ask(id),
            Self::Practice(practice) => practice.ask(id),
            Self::Demo(_) => {}
        }
    }

    pub fn force(&mut self, id: Id, prey: Prey) {
        match self {
            Self::Real { jaws, .. } => jaws.force(id, prey),
            Self::Practice(practice) => practice.later(0.2, id, News::Closed),
            Self::Demo(_) => {}
        }
    }

    pub fn news(&mut self) -> Option<(Id, News)> {
        match self {
            Self::Real { jaws, .. } => jaws.news(),
            Self::Practice(practice) => practice.news(),
            Self::Demo(_) => None,
        }
    }
}

/// How a made-up program takes it when it is asked to close.
#[derive(Clone, Copy, PartialEq)]
enum Manner {
    Closes,
    Stays,
    Tray,
    Refuses,
}

/// A full tank that is the same on every PC.
fn list() -> impl Iterator<Item = (Manner, Program)> {
    use Manner::*;
    [
        ("Browser", 3100, Closes),
        ("Game", 1700, Stays),
        ("Chat", 820, Tray),
        ("Video editor", 640, Stays),
        ("Music", 410, Tray),
        ("Code editor", 330, Closes),
        ("Mail", 260, Closes),
        ("Photos", 190, Closes),
        ("Antivirus", 170, Refuses),
        ("Notes", 120, Closes),
        ("Terminal", 85, Closes),
        ("Calculator", 30, Closes),
    ]
    .into_iter()
    .zip(1..)
    .map(|((name, megabytes, manner), number)| {
        let program = Program {
            id: Id {
                process: number,
                started: 0,
            },
            name: name.into(),
            memory: megabytes << 20,
        };
        (manner, program)
    })
}

/// Time until an eaten made-up program opens again.
const RETURN: f32 = 5.0;

/// Made-up programs that react like real ones.
pub struct Practice {
    open: Vec<(Manner, Program)>,
    changed: bool,
    /// Things that happen after some time.
    coming: Vec<(f32, Id, News)>,
    returning: Vec<(f32, Manner, Program)>,
}

impl Practice {
    fn new() -> Self {
        Self {
            open: list().collect(),
            changed: true,
            coming: Vec::new(),
            returning: Vec::new(),
        }
    }

    fn step(&mut self, seconds: f32) {
        for (time, ..) in &mut self.coming {
            *time -= seconds;
        }
        for (time, ..) in &mut self.returning {
            *time -= seconds;
        }
        while let Some(index) = self.returning.iter().position(|(time, ..)| *time <= 0.0) {
            let (_, manner, mut program) = self.returning.remove(index);
            // A new start is a new program.
            program.id.started += 1;
            self.open.push((manner, program));
            self.changed = true;
        }
    }

    fn programs(&mut self) -> Option<Vec<Program>> {
        std::mem::take(&mut self.changed).then(|| {
            let open = self.open.iter();
            open.map(|(_, program)| program.clone()).collect()
        })
    }

    fn later(&mut self, time: f32, id: Id, news: News) {
        self.coming.push((time, id, news));
    }

    fn ask(&mut self, id: Id) {
        let manner = self.open.iter().find(|(_, program)| program.id == id);
        match manner.map_or(Manner::Closes, |(manner, _)| *manner) {
            Manner::Closes => self.later(0.2, id, News::Closed),
            Manner::Refuses => self.later(0.2, id, News::Refused("protects this PC")),
            Manner::Stays => self.later(1.2, id, News::Stayed(Prey::default())),
            Manner::Tray => {
                self.later(0.2, id, News::Shut);
                self.later(3.0, id, News::Hid(Prey::default()));
            }
        }
    }

    fn news(&mut self) -> Option<(Id, News)> {
        let index = self.coming.iter().position(|(time, ..)| *time <= 0.0)?;
        let (_, id, news) = self.coming.remove(index);
        if news == News::Closed
            && let Some(index) = self.open.iter().position(|(_, program)| program.id == id)
        {
            let (manner, program) = self.open.remove(index);
            self.returning.push((RETURN, manner, program));
            self.changed = true;
        }
        Some((id, news))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(practice: &mut Practice, seconds: f32) -> Vec<News> {
        let mut all = Vec::new();
        for _ in 0..(seconds * 100.0).round() as usize {
            practice.step(0.01);
            all.extend(std::iter::from_fn(|| practice.news()).map(|(_, news)| news));
        }
        all
    }

    fn one(practice: &Practice, manner: Manner) -> Id {
        let mut open = practice.open.iter();
        open.find(|(its, _)| *its == manner).unwrap().1.id
    }

    #[test]
    fn a_closed_program_opens_again_as_a_new_one() {
        let mut practice = Practice::new();
        assert_eq!(practice.programs().unwrap().len(), 12);
        assert!(practice.programs().is_none(), "nothing new");
        let id = one(&practice, Manner::Closes);
        practice.ask(id);
        assert_eq!(wait(&mut practice, 0.5), [News::Closed]);
        assert_eq!(practice.programs().unwrap().len(), 11);
        wait(&mut practice, RETURN);
        let programs = practice.programs().unwrap();
        assert_eq!(programs.len(), 12);
        assert!(programs.iter().all(|program| program.id != id));
    }

    #[test]
    fn every_kind_of_answer_can_be_practiced() {
        let mut practice = Practice::new();
        for (manner, expected) in [
            (Manner::Stays, vec![News::Stayed(Prey::default())]),
            (Manner::Tray, vec![News::Shut, News::Hid(Prey::default())]),
            (Manner::Refuses, vec![News::Refused("protects this PC")]),
        ] {
            practice.ask(one(&practice, manner));
            assert_eq!(wait(&mut practice, 5.0), expected);
        }
        assert_eq!(practice.open.len(), 12, "all of them are still open");
    }

    #[test]
    fn a_forced_program_closes() {
        let mut water = Water::practice();
        let Water::Practice(practice) = &water else {
            unreachable!()
        };
        let id = one(practice, Manner::Stays);
        water.force(id, Prey::default());
        water.step(0.3);
        assert_eq!(water.news(), Some((id, News::Closed)));
    }
}
