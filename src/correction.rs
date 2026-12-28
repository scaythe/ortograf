//! Restores the standard spelling of a text: keeps the most probable sequence of
//! readings of each sentence.

use std::collections::BTreeMap;
use std::slice;

use anyhow::Result;

use crate::model::{LanguageModel, ModelEntry, PrecedingEntries};
use crate::readings::{Reading, ReadingFinder};
use crate::settings::Settings;
use crate::tokens::Token;

/// Number of sequences of readings kept after each token of a sentence.
const KEPT_SEQUENCES: usize = 40;
/// A typed word that is correct in itself is replaced only by a reading at
/// least this many times more probable.
const MIN_REPLACEMENT_RATIO: f64 = 30.0;
/// A reading is doubtful when another one is less than this many times less
/// probable.
const MAX_DOUBT_RATIO: f64 = 30.0;

pub struct Corrector<'a> {
    model: &'a LanguageModel,
    settings: &'a Settings,
}

/// A corrected token that has other readings, almost as probable.
#[derive(Debug, PartialEq, Eq)]
pub struct Doubt {
    /// The position of the token in the text.
    pub index: usize,
    pub alternatives: Vec<String>,
}

/// The readings chosen since the start of a sentence, by their position among
/// the readings of each token, and their score.
#[derive(Clone)]
struct Sequence {
    score: f64,
    choices: Vec<usize>,
}

impl<'a> Corrector<'a> {
    pub fn new(model: &'a LanguageModel, settings: &'a Settings) -> Self {
        Self { model, settings }
    }

    /// Returns the corrected text of each token, in order.
    pub fn correct(&self, tokens: &[Token]) -> Result<Vec<String>> {
        let finder = ReadingFinder::new(self.model, self.settings, tokens);
        let mut texts = Vec::with_capacity(tokens.len());
        for sentence in tokens.split_inclusive(Token::ends_sentence) {
            let readings = finder.find_readings(sentence)?;
            let best = self.find_best_sequence(&borrow_all(&readings))?;
            let chosen = readings.iter().zip(best.choices);
            texts.extend(chosen.map(|(readings, choice)| readings[choice].text.clone()));
        }
        Ok(texts)
    }

    /// Finds the tokens whose reading is uncertain.
    pub fn find_doubts(&self, tokens: &[Token]) -> Result<Vec<Doubt>> {
        let finder = ReadingFinder::new(self.model, self.settings, tokens);
        let mut doubts = Vec::new();
        let mut sentence_start = 0;
        for sentence in tokens.split_inclusive(Token::ends_sentence) {
            let readings = finder.find_readings(sentence)?;
            let sentence_doubts = self.find_sentence_doubts(&readings)?.into_iter();
            doubts.extend(sentence_doubts.map(|(index, alternatives)| Doubt {
                index: sentence_start + index,
                alternatives,
            }));
            sentence_start += sentence.len();
        }
        Ok(doubts)
    }

    /// Returns the doubtful tokens by their position in the sentence, with the
    /// alternatives of each.
    fn find_sentence_doubts(&self, readings: &[Vec<Reading>]) -> Result<Vec<(usize, Vec<String>)>> {
        let best = self.find_best_sequence(&borrow_all(readings))?;
        let mut doubts = Vec::new();
        for index in 0..readings.len() {
            doubts.push((index, self.find_alternatives(readings, &best, index)?));
        }
        doubts.retain(|(_, alternatives)| !alternatives.is_empty());
        Ok(doubts)
    }

    /// Returns the other texts of a token that are almost as probable as the one
    /// of the best sequence.
    fn find_alternatives(
        &self,
        readings: &[Vec<Reading>],
        best: &Sequence,
        index: usize,
    ) -> Result<Vec<String>> {
        let chosen = &readings[index][best.choices[index]].text;
        let mut alternatives = Vec::new();
        for reading in readings[index]
            .iter()
            .filter(|reading| reading.text != *chosen)
        {
            if best.score - self.score_with(readings, index, reading)? < MAX_DOUBT_RATIO.ln() {
                alternatives.push(reading.text.clone());
            }
        }
        Ok(alternatives)
    }

    /// Returns the score of the best sequence that holds this reading.
    fn score_with(
        &self,
        readings: &[Vec<Reading>],
        index: usize,
        reading: &Reading,
    ) -> Result<f64> {
        let mut imposed = borrow_all(readings);
        imposed[index] = slice::from_ref(reading);
        Ok(self.find_best_sequence(&imposed)?.score)
    }

    fn find_best_sequence(&self, readings: &[&[Reading]]) -> Result<Sequence> {
        let start = Sequence {
            score: 0.0,
            choices: Vec::new(),
        };
        let mut sequences = BTreeMap::from([(self.model.find_start_entries()?, start)]);
        for token_readings in readings {
            sequences = self.extend_sequences(&sequences, token_readings)?;
        }
        self.end_sequences(sequences)
    }

    fn extend_sequences(
        &self,
        sequences: &BTreeMap<PrecedingEntries, Sequence>,
        readings: &[Reading],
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
        reading: &Reading,
    ) -> Result<(PrecedingEntries, f64)> {
        let (last, score) = self.score_entries(last, &reading.entries)?;
        if reading.is_typed {
            return Ok((last, score + MIN_REPLACEMENT_RATIO.ln()));
        }
        Ok((last, score))
    }

    fn score_entries(
        &self,
        mut last: PrecedingEntries,
        entries: &[Option<ModelEntry>],
    ) -> Result<(PrecedingEntries, f64)> {
        let mut score = 0.0;
        for entry in entries {
            score += self.model.score(last, entry.as_ref())?;
            last = [last[1], entry.as_ref().map(|entry| entry.id)];
        }
        Ok((last, score))
    }

    /// Adds the end of the sentence to the sequences, and returns the best one.
    fn end_sequences(&self, sequences: BTreeMap<PrecedingEntries, Sequence>) -> Result<Sequence> {
        let end = [Some(self.model.find_sentence_end()?)];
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

fn borrow_all(readings: &[Vec<Reading>]) -> Vec<&[Reading]> {
    readings.iter().map(Vec::as_slice).collect()
}

fn keep_best(
    sequences: &mut BTreeMap<PrecedingEntries, Sequence>,
    last: PrecedingEntries,
    new: Sequence,
) {
    let is_worse = |kept: &Sequence| kept.score >= new.score;
    if !sequences.get(&last).is_some_and(is_worse) {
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

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::model::build_model;
    use crate::tokens::{TokenKind, normalize_word, tokenize};

    const SENTENCES: [&str; 6] = [
        "Il va à la mer.",
        "Il a la clé.",
        "Où est l'homme qui a mangé ?",
        "Pierre ou Marie mange.",
        "Il est marié.",
        "Un chat dans l'appartement.",
    ];
    const SETTINGS: &str = r#"
        words = ["git", "Zoé"]
        [abbreviations]
        ds = "dans"
        ajd = "aujourd'hui"
    "#;

    #[test]
    fn correct_chooses_the_reading_from_the_context() {
        assert_eq!(correct("il va a la mer"), "il va à la mer");
        assert_eq!(correct("il a la cle"), "il a la clé");
    }

    #[test]
    fn correct_restores_the_letters_that_a_word_lacks() {
        assert_eq!(correct("l'ome qi a mange"), "l'homme qui a mangé");
    }

    #[test]
    fn correct_keeps_a_known_word_typed_with_more_than_its_simplified_form() {
        assert_eq!(correct("salle"), "salle");
        assert_eq!(correct("où"), "où");
    }

    #[test]
    fn correct_keeps_capitals_apostrophes_and_spaces() {
        assert_eq!(correct("Ou  est\nl’ome ?"), "Où  est\nl’homme ?");
    }

    #[test]
    fn correct_keeps_a_known_name_inside_a_sentence() {
        assert_eq!(correct("Pierre ou Marie"), "Pierre ou Marie");
    }

    #[test]
    fn correct_keeps_unknown_words_and_code() {
        let text = "xyzzy ù `il va a la mer` src/cle.rs";

        assert_eq!(correct(text), text);
    }

    #[test]
    fn correct_applies_the_settings() {
        assert_eq!(correct("git"), "git");
        assert_eq!(correct("zoe"), "Zoé");
        assert_eq!(
            correct("Ds l'apartement ajd"),
            "Dans l'appartement aujourd'hui"
        );
    }

    #[test]
    fn correct_accepts_an_empty_text() {
        assert_eq!(correct(""), "");
    }

    fn correct(text: &str) -> String {
        let sentences = SENTENCES.map(str::to_owned);
        let lexicon = sentences
            .iter()
            .flat_map(|sentence| tokenize(sentence))
            .filter(|token| token.kind == TokenKind::Word)
            .map(|token| (normalize_word(token.text), 1.0))
            .chain([
                ("gît".to_owned(), 1.0),
                ("sale".to_owned(), 1.0),
                ("salle".to_owned(), 1.0),
            ])
            .collect();
        let connection = Connection::open_in_memory().unwrap();
        let model = build_model(connection, &sentences, &lexicon).unwrap();
        let settings = Settings::parse(SETTINGS).unwrap();
        let corrector = Corrector::new(&model, &settings);
        corrector.correct(&tokenize(text)).unwrap().concat()
    }
}
