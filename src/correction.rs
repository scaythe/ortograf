//! Restores the standard spelling of a text: finds the possible readings of
//! each word, then the most probable sequence of readings.

use std::collections::BTreeMap;

use anyhow::Result;

use crate::model::{LanguageModel, ModelEntry, PrecedingEntries, normalize_word};
use crate::settings::Settings;
use crate::simplify::SimplifiedForm;
use crate::tokens::{Token, TokenKind, tokenize};

/// Number of sequences of readings kept after each word of a sentence.
const KEPT_SEQUENCES: usize = 40;

pub struct Corrector<'a> {
    model: &'a LanguageModel,
    settings: &'a Settings,
}

/// A possible text for a token.
struct Reading {
    text: String,
    /// The entries of the model for this text. `None` is an unknown word.
    entries: Vec<Option<ModelEntry>>,
}

/// The readings chosen since the start of a sentence, and their score.
#[derive(Clone)]
struct Sequence {
    score: f64,
    texts: Vec<String>,
}

impl<'a> Corrector<'a> {
    pub fn new(model: &'a LanguageModel, settings: &'a Settings) -> Self {
        Self { model, settings }
    }

    /// Returns the corrected text of each token, in order.
    pub fn correct(&self, tokens: &[Token]) -> Result<Vec<String>> {
        let mut texts = Vec::with_capacity(tokens.len());
        for sentence in tokens.split_inclusive(Token::ends_sentence) {
            texts.extend(self.correct_sentence(sentence)?);
        }
        Ok(texts)
    }

    fn correct_sentence(&self, sentence: &[Token]) -> Result<Vec<String>> {
        let first_word = sentence
            .iter()
            .position(|token| token.kind == TokenKind::Word);
        let start = Sequence {
            score: 0.0,
            texts: Vec::new(),
        };
        let mut sequences = BTreeMap::from([(self.model.find_start_entries()?, start)]);
        for (index, token) in sentence.iter().enumerate() {
            let starts_sentence = Some(index) == first_word;
            sequences =
                self.extend_sequences(&sequences, &self.find_readings(token, starts_sentence)?)?;
        }
        self.choose_sequence(sequences)
    }

    fn extend_sequences(
        &self,
        sequences: &BTreeMap<PrecedingEntries, Sequence>,
        readings: &[Reading],
    ) -> Result<BTreeMap<PrecedingEntries, Sequence>> {
        let mut extended = BTreeMap::new();
        for (last, sequence) in sequences {
            for reading in readings {
                let (new_last, new) = self.extend_sequence(*last, sequence, reading)?;
                keep_best(&mut extended, new_last, new);
            }
        }
        Ok(drop_worst(extended))
    }

    /// Adds a reading to a sequence, and returns its new last entries with it.
    fn extend_sequence(
        &self,
        last: PrecedingEntries,
        sequence: &Sequence,
        reading: &Reading,
    ) -> Result<(PrecedingEntries, Sequence)> {
        let (last, score) = self.score_entries(last, &reading.entries)?;
        let mut texts = sequence.texts.clone();
        texts.push(reading.text.clone());
        let score = sequence.score + score;
        Ok((last, Sequence { score, texts }))
    }

    /// Returns the score of the entries, and the last two entries after them.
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

    fn choose_sequence(
        &self,
        sequences: BTreeMap<PrecedingEntries, Sequence>,
    ) -> Result<Vec<String>> {
        let end = [Some(self.model.find_sentence_end()?)];
        let mut best: Option<Sequence> = None;
        for (last, mut sequence) in sequences {
            sequence.score += self.score_entries(last, &end)?.1;
            if best.as_ref().is_none_or(|best| sequence.score > best.score) {
                best = Some(sequence);
            }
        }
        Ok(best.expect("each token has a reading").texts)
    }

    fn find_readings(&self, token: &Token, starts_sentence: bool) -> Result<Vec<Reading>> {
        match token.kind {
            TokenKind::Space => Ok(vec![Reading {
                text: token.text.to_owned(),
                entries: vec![],
            }]),
            TokenKind::Verbatim => {
                let entries = vec![Some(self.model.find_verbatim()?)];
                Ok(vec![Reading {
                    text: token.text.to_owned(),
                    entries,
                }])
            }
            TokenKind::Mark => Ok(vec![self.keep(token.text)?]),
            TokenKind::Word => self.find_word_readings(token.text, starts_sentence),
        }
    }

    fn find_word_readings(&self, typed: &str, starts_sentence: bool) -> Result<Vec<Reading>> {
        if let Some(expansion) = self.settings.expand(typed) {
            return Ok(vec![self.keep(&copy_style(typed, expansion))?]);
        }
        if let Some(word) = self.settings.find_word(typed) {
            return Ok(vec![self.keep(&copy_style(typed, word))?]);
        }

        let normalized = normalize_word(typed);
        let form = SimplifiedForm::of(typed);
        let known = self.model.find_entry(&normalized)?;
        if known.is_none() && typed.chars().count() == 1 {
            return Ok(vec![self.keep(typed)?]);
        }
        if known.is_some() && (form.as_str() != normalized || is_name(typed, starts_sentence)) {
            return Ok(vec![self.keep(typed)?]);
        }
        if known.is_none()
            && let Some(word) = self.settings.find_word_by_form(&form)
        {
            return Ok(vec![self.keep(&copy_style(typed, word))?]);
        }

        let mut readings = Vec::new();
        for entry in self.model.find_readings(&form)? {
            readings.push(Reading {
                text: copy_style(typed, &entry.text),
                entries: vec![Some(entry)],
            });
        }
        if known.is_none() {
            readings.push(self.keep(typed)?);
        }
        Ok(readings)
    }

    fn keep(&self, text: &str) -> Result<Reading> {
        let entries = tokenize(text)
            .iter()
            .filter(|token| token.kind != TokenKind::Space)
            .map(|token| self.model.find_entry(&normalize_word(token.text)))
            .collect::<Result<_>>()?;
        Ok(Reading {
            text: text.to_owned(),
            entries,
        })
    }
}

fn is_name(typed: &str, starts_sentence: bool) -> bool {
    typed.starts_with(char::is_uppercase) && !starts_sentence
}

/// Gives to a word the initial capital and the apostrophe of the typed one.
fn copy_style(typed: &str, word: &str) -> String {
    let word = if typed.contains('’') {
        word.replace('\'', "’")
    } else {
        word.to_owned()
    };
    if !typed.starts_with(char::is_uppercase) {
        return word;
    }
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |initial| {
        initial.to_uppercase().chain(letters).collect()
    })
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
