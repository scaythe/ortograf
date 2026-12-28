//! Guesses how a word is pronounced, from the graphemes of the French words.

use std::collections::BTreeMap;
use std::mem;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension};

use crate::graphemes::{CONTEXT_LENGTH, Grapheme, simplify_letters};
use crate::pronunciation::Pronunciation;

/// Number of ways to read the start of a word kept after each letter.
const KEPT_STARTS: usize = 20;
const MAX_GUESSES: usize = 10;
/// Number of letters of the longest graphemes, such as "aient".
const MAX_LETTERS: usize = 5;
/// Factor applied each time that a sequence was never met, and that the
/// probability uses one grapheme of context less ("stupid backoff"). A higher
/// one lets the letters be read in ways that no French word has.
const BACKOFF: f64 = 0.1;

/// A possible pronunciation of a word.
#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    pub pronunciation: Pronunciation,
    /// The probabilities of all the pronunciations of a word add up to one.
    pub probability: f64,
}

pub struct Pronouncer<'a> {
    connection: &'a Connection,
}

/// The identifier of a grapheme in the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct GraphemeId(pub u32);

/// A grapheme that some letters can be.
struct Candidate {
    id: GraphemeId,
    sounds: String,
}

/// What tells apart two ways to read the start of a word.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Start {
    context: [GraphemeId; CONTEXT_LENGTH],
    sounds: String,
}

/// The ways to read the start of a word, with their probability.
type Starts = BTreeMap<Start, f64>;

impl<'a> Pronouncer<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// Returns the most probable pronunciations of a word, the best first. A text
    /// that is not made of French letters has none.
    pub fn guess(&self, word: &str) -> Result<Vec<Guess>> {
        let letters: Vec<char> = simplify_letters(word).chars().collect();
        let mut starts = vec![Starts::new(); letters.len() + 1];
        starts[0] = self.start_word()?;
        for position in 0..letters.len() {
            let best = keep_best(mem::take(&mut starts[position]));
            for length in 1..=MAX_LETTERS.min(letters.len() - position) {
                let group: String = letters[position..position + length].iter().collect();
                self.extend_starts(&best, &group, &mut starts[position + length])?;
            }
        }
        self.end_word(&starts[letters.len()])
    }

    fn start_word(&self) -> Result<Starts> {
        let start = Start {
            context: [self.find_marker(&Grapheme::start())?; CONTEXT_LENGTH],
            sounds: String::new(),
        };
        Ok(Starts::from([(start, 1.0)]))
    }

    /// Adds the starts that continue these ones with a group of letters.
    fn extend_starts(
        &self,
        starts: &[(Start, f64)],
        letters: &str,
        extended: &mut Starts,
    ) -> Result<()> {
        for candidate in self.find_candidates(letters)? {
            for (start, probability) in starts {
                let probability = probability * self.score(&start.context, candidate.id)?;
                let kept = extended.entry(start.extend(&candidate)).or_default();
                *kept = kept.max(probability);
            }
        }
        Ok(())
    }

    fn end_word(&self, starts: &Starts) -> Result<Vec<Guess>> {
        let end = self.find_marker(&Grapheme::end())?;
        let mut probabilities: BTreeMap<Pronunciation, f64> = BTreeMap::new();
        for (start, probability) in starts {
            let pronunciation = Pronunciation::from_lexique(&start.sounds);
            *probabilities.entry(pronunciation).or_default() +=
                probability * self.score(&start.context, end)?;
        }
        Ok(sort_guesses(probabilities))
    }

    /// Returns the probability of a grapheme after others.
    fn score(&self, context: &[GraphemeId], grapheme: GraphemeId) -> Result<f64> {
        if let Some(probability) = self.find_probability(context, grapheme)? {
            return Ok(probability);
        }
        let shorter = context.get(1..).context("a grapheme has no probability")?;
        Ok(BACKOFF * self.score(shorter, grapheme)?)
    }

    fn find_probability(
        &self,
        context: &[GraphemeId],
        grapheme: GraphemeId,
    ) -> Result<Option<f64>> {
        let mut query = self.connection.prepare_cached(
            "SELECT probability FROM grapheme_sequences WHERE context = ? AND grapheme = ?",
        )?;
        let context = write_context(context.iter().copied());
        let probability = query.query_row((context, grapheme.0), |row| row.get(0));
        Ok(probability.optional()?)
    }

    fn find_candidates(&self, letters: &str) -> Result<Vec<Candidate>> {
        let mut query = self
            .connection
            .prepare_cached("SELECT id, sounds FROM graphemes WHERE letters = ? ORDER BY id")?;
        let candidates = query.query_map([letters], |row| {
            Ok(Candidate {
                id: GraphemeId(row.get("id")?),
                sounds: row.get("sounds")?,
            })
        })?;
        Ok(candidates.collect::<Result<_, _>>()?)
    }

    fn find_marker(&self, marker: &Grapheme) -> Result<GraphemeId> {
        let candidates = self.find_candidates(&marker.letters)?;
        let found = candidates.first().map(|candidate| candidate.id);
        found.with_context(|| format!("the model lacks {}: build it again", marker.letters))
    }
}

impl Start {
    fn extend(&self, candidate: &Candidate) -> Self {
        let [_, last] = self.context;
        Self {
            context: [last, candidate.id],
            sounds: format!("{}{}", self.sounds, candidate.sounds),
        }
    }
}

/// Writes the graphemes before another one as the model holds them.
pub fn write_context(ids: impl Iterator<Item = GraphemeId>) -> String {
    ids.map(|id| id.0.to_string()).collect::<Vec<_>>().join(" ")
}

fn keep_best(starts: Starts) -> Vec<(Start, f64)> {
    let mut sorted: Vec<_> = starts.into_iter().collect();
    sorted.sort_by(|(_, a), (_, b)| b.total_cmp(a));
    sorted.truncate(KEPT_STARTS);
    sorted
}

fn sort_guesses(probabilities: BTreeMap<Pronunciation, f64>) -> Vec<Guess> {
    let total: f64 = probabilities.values().sum();
    let mut guesses: Vec<_> = probabilities
        .into_iter()
        .map(|(pronunciation, probability)| Guess {
            pronunciation,
            probability: probability / total,
        })
        .collect();
    guesses.sort_by(|a, b| b.probability.total_cmp(&a.probability));
    guesses.truncate(MAX_GUESSES);
    guesses
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LexiconWord, Model, ModelSources, build_model};

    #[test]
    fn guess_sorts_the_pronunciations_by_probability() {
        let model = build();

        let actual = model.pronouncer().guess("cha").unwrap();

        let expected = [("Sa", 0.75), ("ka", 0.25)].map(|(sounds, probability)| Guess {
            pronunciation: Pronunciation::from_lexique(sounds),
            probability,
        });
        assert_eq!(actual, expected);
    }

    #[test]
    fn guess_finds_nothing_for_a_text_without_french_letters() {
        let model = build();

        assert_eq!(model.pronouncer().guess("слово").unwrap(), []);
    }

    /// Builds a model where "cha" is read "Sa" three times out of four.
    fn build() -> Model {
        let read = |letters, sounds| Grapheme::from_lexique(letters, sounds);
        let soft = vec![read("ch", "S"), read("a", "a")];
        let hard = vec![read("ch", "k"), read("a", "a")];
        let word = LexiconWord {
            frequency: 1.0,
            ..LexiconWord::default()
        };
        let sources = ModelSources {
            sentences: vec!["Oui.".to_owned()],
            lexicon: [("oui".to_owned(), word)].into(),
            graphemes: [vec![hard; 3], vec![soft; 9]].concat(),
            ..ModelSources::default()
        };
        build_model(Connection::open_in_memory().unwrap(), &sources).unwrap()
    }
}
