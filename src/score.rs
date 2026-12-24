//! What the shark has eaten since Chum started. Pure math.

use crate::stage::Pop as Label;

const MB: f64 = 1024.0 * 1024.0;
/// How long the number that rises from a meal is there.
const POP: f32 = 1.3;
const FLASH: f32 = 0.5;

/// An amount of memory for people.
pub fn amount(bytes: f64) -> String {
    let megabytes = bytes / MB;
    if megabytes < 999.5 {
        format!("{megabytes:.0} MB")
    } else {
        format!("{:.1} GB", megabytes / 1024.0)
    }
}

struct Meal {
    name: String,
    memory: u64,
}

/// The number that rises from a meal.
struct Pop {
    text: String,
    at: [f32; 2],
    age: f32,
    big: bool,
}

#[derive(Default)]
pub struct Score {
    meals: Vec<Meal>,
    /// The total on the card. It runs after the real one.
    shown: f64,
    since_meal: Option<f32>,
    pop: Option<Pop>,
}

impl Score {
    pub fn eat(&mut self, name: &str, memory: u64, at: [f32; 2], big: bool) {
        self.meals.push(Meal {
            name: name.to_owned(),
            memory,
        });
        self.since_meal = Some(0.0);
        self.pop = Some(Pop {
            text: format!("+{}", amount(memory as f64)),
            at,
            age: 0.0,
            big,
        });
    }

    fn total(&self) -> f64 {
        // As whole numbers, because an empty sum of `f64` is -0.
        self.meals.iter().map(|meal| meal.memory).sum::<u64>() as f64
    }

    pub fn step(&mut self, seconds: f32) {
        let gap = self.total() - self.shown;
        self.shown += gap * (1.0 - (-7.0 * seconds as f64).exp());
        // The last bit would take forever.
        if gap.abs() < MB / 2.0 {
            self.shown = self.total();
        }
        self.since_meal = self
            .since_meal
            .map(|time| time + seconds)
            .filter(|time| *time < FLASH);
        if let Some(pop) = &mut self.pop {
            pop.age += seconds;
        }
        self.pop.take_if(|pop| pop.age > POP);
    }

    pub fn is_empty(&self) -> bool {
        self.meals.is_empty()
    }

    /// The big number on the card.
    pub fn eaten(&self) -> String {
        amount(self.shown)
    }

    /// The line below it.
    pub fn details(&self) -> String {
        let biggest = self.meals.iter().max_by_key(|meal| meal.memory);
        match (self.meals.len(), biggest) {
            (_, None) => "nothing yet, take a bite".into(),
            (1, Some(meal)) => format!("1 fish: {}", meal.name),
            (count, Some(meal)) => format!("{count} fish, biggest: {}", meal.name),
        }
    }

    /// From 1 right after a meal to 0.
    pub fn flash(&self) -> f32 {
        self.since_meal.map_or(0.0, |time| 1.0 - time / FLASH)
    }

    /// The rising number, its place, and how solid it is. `scale` is the pixel size.
    pub fn pop(&self, scale: f32) -> Option<Label<'_>> {
        self.pop.as_ref().map(|pop| {
            let share = pop.age / POP;
            // Fast at first.
            let rise = 1.0 - (1.0 - share).powi(3);
            let at = [pop.at[0], pop.at[1] - scale * (12.0 + 16.0 * rise)];
            Label {
                text: &pop.text,
                at,
                opacity: ((1.0 - share) * 3.0).min(1.0),
                big: pop.big,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(score: &mut Score, seconds: f32) {
        for _ in 0..(seconds * 100.0) as usize {
            score.step(0.01);
        }
    }

    #[test]
    fn amounts() {
        assert_eq!(amount(371.4 * MB), "371 MB");
        assert_eq!(amount(999.6 * MB), "1.0 GB");
        assert_eq!(amount(2970.0 * MB), "2.9 GB");
    }

    #[test]
    fn meals_add_up_and_the_card_counts_up_to_them() {
        let mut score = Score::default();
        assert!(score.is_empty());
        score.step(0.01);
        assert_eq!(score.eaten(), "0 MB");
        score.eat("Zed", 100 << 20, [0.0; 2], false);
        score.eat("Firefox", 600 << 20, [0.0; 2], true);
        assert_eq!(score.pop(5.0).unwrap().text, "+600 MB");
        assert_eq!(score.flash(), 1.0);
        wait(&mut score, 0.1);
        assert_ne!(score.eaten(), "700 MB");
        wait(&mut score, 3.0);
        assert_eq!(score.eaten(), "700 MB");
        assert_eq!(score.details(), "2 fish, biggest: Firefox");
        assert!(score.pop(5.0).is_none() && score.flash() == 0.0);
    }
}
