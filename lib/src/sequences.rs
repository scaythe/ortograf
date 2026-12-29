//! Finds the most probable sequence of readings of a sentence.

use std::collections::BTreeMap;

use anyhow::Result;

use crate::readings::Origin;
use crate::statistics::{Entry, PrecedingEntries, Statistics, UNKNOWN_WORD_PROBABILITY};

/// Number of sequences of readings kept after each token of a sentence.
const KEPT_SEQUENCES: usize = 40;
/// A typed word that is correct in itself is replaced only by a reading at
/// least this many times more probable.
const MIN_REPLACEMENT_RATIO: f64 = 30.0;
/// A reading with other letters than a typed word that exists, such as "salle"
/// for "sale", is made this many times less probable. It is an error more often
/// than a reading that only adds accents.
const OTHER_LETTERS_HANDICAP: f64 = 3.0;
/// A word with more diacritics than a typed one that exists, such as "désolé" for
/// "désole", is made this many times less probable. A word typed with some
/// diacritics is complete more often than one typed without any.
const MORE_DIACRITICS_HANDICAP: f64 = 3.0;
/// A word without a diacritic of the typed one, such as "intéresse" for
/// "interessé", is made this many times less probable. A typed diacritic is
/// rarely wrong, but "chapître" has to give "chapitre".
const FEWER_DIACRITICS_HANDICAP: f64 = 1000.0;
/// A word that only sounds like the typed one is made this many times less
/// probable, on top of the probability of its pronunciation. Without this, it
/// would replace too many foreign words.
const PRONUNCIATION_HANDICAP: f64 = 10.0;
/// An English word that only lacks the diacritics of a French one, such as
/// "immediate" for "immédiate", is made this many times less probable.
const ENGLISH_HOMOGRAPH_HANDICAP: f64 = 100.0;

/// What the statistics know of a reading.
pub struct ReadingEntries {
    /// The entries of the parts of the reading. `None` is an unknown word.
    pub entries: Vec<Option<Entry>>,
    pub origin: Origin,
}

/// The readings chosen since the start of a sentence.
#[derive(Clone)]
pub struct Sequence {
    /// The logarithm of the probability of the readings.
    pub score: f64,
    /// The position of each chosen reading among the readings of its token.
    pub choices: Vec<usize>,
}

pub struct SequenceFinder<'a> {
    statistics: &'a Statistics<'a>,
}

impl<'a> SequenceFinder<'a> {
    pub fn new(statistics: &'a Statistics<'a>) -> Self {
        Self { statistics }
    }

    /// Finds the best sequence, from the readings of each token.
    pub fn find_best(&self, readings: &[&[ReadingEntries]]) -> Result<Sequence> {
        let start = Sequence {
            score: 0.0,
            choices: Vec::new(),
        };
        let mut sequences = BTreeMap::from([(self.statistics.find_start_entries()?, start)]);
        for token_readings in readings {
            sequences = self.extend_sequences(&sequences, token_readings)?;
        }
        self.end_sequences(sequences)
    }

    fn extend_sequences(
        &self,
        sequences: &BTreeMap<PrecedingEntries, Sequence>,
        readings: &[ReadingEntries],
    ) -> Result<BTreeMap<PrecedingEntries, Sequence>> {
        let mut extended = BTreeMap::new();
        for (last, sequence) in sequences {
            for (choice, reading) in readings.iter().enumerate() {
                let (last, score) = self.score_reading(*last, reading)?;
                let choices = sequence.choices.iter().copied().chain([choice]).collect();
                let score = sequence.score + score;
                keep_best(&mut extended, last, Sequence { score, choices });
            }
        }
        Ok(drop_worst(extended))
    }

    /// Returns the score of a reading, and the last two entries after it.
    fn score_reading(
        &self,
        last: PrecedingEntries,
        reading: &ReadingEntries,
    ) -> Result<(PrecedingEntries, f64)> {
        let (last, score) = self.score_entries(last, &reading.entries)?;
        Ok((last, score + weigh_origin(reading.origin)))
    }

    fn score_entries(
        &self,
        mut last: PrecedingEntries,
        entries: &[Option<Entry>],
    ) -> Result<(PrecedingEntries, f64)> {
        let mut score = 0.0;
        for entry in entries {
            score += self.statistics.score(last, entry.as_ref())?;
            last = [last[1], entry.as_ref().map(|entry| entry.id)];
        }
        Ok((last, score))
    }

    /// Adds the end of the sentence to the sequences, and returns the best one.
    fn end_sequences(&self, sequences: BTreeMap<PrecedingEntries, Sequence>) -> Result<Sequence> {
        let end = [Some(self.statistics.find_sentence_end()?)];
        let mut best: Option<Sequence> = None;
        for (last, mut sequence) in sequences {
            sequence.score += self.score_entries(last, &end)?.1;
            if best.as_ref().is_none_or(|best| sequence.score > best.score) {
                best = Some(sequence);
            }
        }
        Ok(best.expect("each token has a reading"))
    }
}

/// Returns what the origin of a reading adds to its score.
fn weigh_origin(origin: Origin) -> f64 {
    match origin {
        Origin::Typed => MIN_REPLACEMENT_RATIO.ln(),
        Origin::Kept | Origin::Spelling => 0.0,
        Origin::FewerDiacritics => -FEWER_DIACRITICS_HANDICAP.ln(),
        Origin::MoreDiacritics => -MORE_DIACRITICS_HANDICAP.ln(),
        Origin::OtherLetters => -OTHER_LETTERS_HANDICAP.ln(),
        Origin::English { probability } => (probability / UNKNOWN_WORD_PROBABILITY).ln(),
        Origin::EnglishHomograph { probability } => {
            (probability / UNKNOWN_WORD_PROBABILITY / ENGLISH_HOMOGRAPH_HANDICAP).ln()
        }
        Origin::Pronunciation { probability } | Origin::VerbForm { probability } => {
            (probability / PRONUNCIATION_HANDICAP).ln()
        }
    }
}

fn keep_best(
    sequences: &mut BTreeMap<PrecedingEntries, Sequence>,
    last: PrecedingEntries,
    new: Sequence,
) {
    let is_at_least_as_good = |kept: &Sequence| kept.score >= new.score;
    if !sequences.get(&last).is_some_and(is_at_least_as_good) {
        sequences.insert(last, new);
    }
}

fn drop_worst(
    sequences: BTreeMap<PrecedingEntries, Sequence>,
) -> BTreeMap<PrecedingEntries, Sequence> {
    let mut sorted: Vec<_> = sequences.into_iter().collect();
    sorted.sort_by(|(_, a), (_, b)| b.score.total_cmp(&a.score));
    sorted.truncate(KEPT_SEQUENCES);
    sorted.into_iter().collect()
}
