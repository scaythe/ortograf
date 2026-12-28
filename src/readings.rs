//! Finds the possible readings of each token of a text.

use std::collections::HashSet;

use anyhow::Result;

use crate::model::{LanguageModel, ModelEntry, simplify_compound};
use crate::settings::Settings;
use crate::simplify::{SimplifiedForm, VOWELS};
use crate::tokens::{ELIDED_WORDS, HYPHEN, Token, TokenKind, normalize_word, tokenize};

const SINGLE_SPACE: &str = " ";

/// A possible text for a token.
pub struct Reading {
    pub text: String,
    /// The entries of the model for this text. `None` is an unknown word.
    pub entries: Vec<Option<ModelEntry>>,
    /// Tells whether this text is the typed one, apart from capitals, and is
    /// correct in itself.
    pub is_typed: bool,
}

pub struct ReadingFinder<'a> {
    model: &'a LanguageModel,
    settings: &'a Settings,
    foreign_words: HashSet<String>,
}

impl<'a> ReadingFinder<'a> {
    /// The words marked by a single underscore in the text are foreign in the
    /// whole text.
    pub fn new(model: &'a LanguageModel, settings: &'a Settings, text: &[Token]) -> Self {
        let foreign_words = text
            .iter()
            .filter(|token| token.kind == TokenKind::Italic && token.is_marked_once())
            .map(|token| normalize_word(token.content()))
            .collect();
        Self {
            model,
            settings,
            foreign_words,
        }
    }

    /// Returns at least one reading for each token of a sentence.
    pub fn find_readings(&self, sentence: &[Token]) -> Result<Vec<Vec<Reading>>> {
        let first_word = sentence
            .iter()
            .position(|token| token.kind == TokenKind::Word);
        (0..sentence.len())
            .map(|index| match sentence[index].kind {
                TokenKind::Space => self.read_space(sentence, index),
                TokenKind::Mark => Ok(vec![self.keep(sentence[index].text)?]),
                TokenKind::Word => self.read_word(sentence[index].text, Some(index) == first_word),
                TokenKind::Verbatim | TokenKind::Italic | TokenKind::Code => {
                    Ok(vec![self.keep_verbatim(sentence[index].text)?])
                }
            })
            .collect()
    }

    /// A space between two words can stand for the hyphen of a compound.
    fn read_space(&self, sentence: &[Token], index: usize) -> Result<Vec<Reading>> {
        let space = Reading {
            text: sentence[index].text.to_owned(),
            entries: vec![],
            is_typed: true,
        };
        let around = &sentence[index.saturating_sub(1)..sentence.len().min(index + 2)];
        let [before, _, after] = around else {
            return Ok(vec![space]);
        };
        let joins_words = before.kind == TokenKind::Word && after.kind == TokenKind::Word;
        if !joins_words || sentence[index].text != SINGLE_SPACE {
            return Ok(vec![space]);
        }
        let form = simplify_compound(around);
        if self.model.find_compounds(&form)?.is_empty() {
            return Ok(vec![space]);
        }
        Ok(vec![space, self.keep(HYPHEN)?])
    }

    fn read_word(&self, typed: &str, starts_sentence: bool) -> Result<Vec<Reading>> {
        let normalized = normalize_word(typed);
        if self.foreign_words.contains(&normalized) {
            return Ok(vec![self.keep_verbatim(typed)?]);
        }
        if let Some(expansion) = self.settings.expand(typed) {
            return Ok(vec![self.keep(&copy_style(typed, expansion))?]);
        }
        if let Some(word) = self.settings.find_word(typed) {
            return Ok(vec![self.keep(&copy_style(typed, word))?]);
        }

        let form = SimplifiedForm::of(typed);
        if let Some(known) = self.model.find_entry(&normalized)? {
            let is_certain =
                form.as_str() != normalized || is_capitalized_inside(typed, starts_sentence);
            if is_certain {
                return Ok(vec![write_reading(typed, vec![known])]);
            }
            return self.read_form(typed, &form);
        }
        if typed.chars().count() == 1 {
            return Ok(vec![self.keep(typed)?]);
        }
        if let Some(word) = self.settings.find_word_by_form(&form) {
            return Ok(vec![self.keep(&copy_style(typed, word))?]);
        }
        let mut readings = self.read_form(typed, &form)?;
        readings.push(self.keep(typed)?);
        Ok(readings)
    }

    /// Returns the words and the compounds that this form can stand for, alone
    /// or after an elided word.
    fn read_form(&self, typed: &str, form: &SimplifiedForm) -> Result<Vec<Reading>> {
        let mut texts = self.find_texts(form)?;
        for elided in ELIDED_WORDS {
            texts.extend(self.find_elided_texts(form, elided)?);
        }
        texts
            .iter()
            .map(|text| self.read_text(typed, text))
            .collect()
    }

    /// Returns the texts that start with this elided word.
    fn find_elided_texts(&self, form: &SimplifiedForm, elided: &str) -> Result<Vec<String>> {
        let Some(rest) = form.strip_elided(elided) else {
            return Ok(vec![]);
        };
        let texts = self.find_texts(&rest)?.into_iter();
        Ok(texts
            .filter(|text| allows_elision(text))
            .map(|text| format!("{elided}{text}"))
            .collect())
    }

    fn find_texts(&self, form: &SimplifiedForm) -> Result<Vec<String>> {
        let words = self.model.find_readings(form)?.into_iter();
        let mut texts: Vec<String> = words.map(|entry| entry.text).collect();
        texts.extend(self.model.find_compounds(form)?);
        Ok(texts)
    }

    fn read_text(&self, typed: &str, text: &str) -> Result<Reading> {
        let entries: Option<Vec<_>> = tokenize(text)
            .iter()
            .map(|token| self.model.find_entry(token.text))
            .collect::<Result<_>>()?;
        match entries {
            Some(entries) => Ok(write_reading(typed, entries)),
            None => self.keep(&copy_style(typed, text)),
        }
    }

    /// Reads a text as it is.
    fn keep(&self, text: &str) -> Result<Reading> {
        let entries = tokenize(text)
            .iter()
            .filter(|token| !token.is_space())
            .map(|token| self.model.find_entry(&normalize_word(token.text)))
            .collect::<Result<_>>()?;
        Ok(Reading {
            text: text.to_owned(),
            entries,
            is_typed: false,
        })
    }

    fn keep_verbatim(&self, text: &str) -> Result<Reading> {
        Ok(Reading {
            text: text.to_owned(),
            entries: vec![Some(self.model.find_verbatim()?)],
            is_typed: false,
        })
    }
}

fn is_capitalized_inside(typed: &str, starts_sentence: bool) -> bool {
    typed.starts_with(char::is_uppercase) && !starts_sentence
}

/// Tells whether the word before this one can be elided. The model decides for
/// the h, which prevents it in some words.
fn allows_elision(word: &str) -> bool {
    let form = SimplifiedForm::of(word);
    word.starts_with('h') || form.as_str().starts_with(|letter| VOWELS.contains(letter))
}

/// Writes known words together, with the capitals of the names.
fn write_reading(typed: &str, entries: Vec<ModelEntry>) -> Reading {
    let normalized: String = entries.iter().map(|entry| entry.text.as_str()).collect();
    let text: String = entries
        .iter()
        .map(|entry| match entry.is_name {
            true => capitalize(&entry.text),
            false => entry.text.clone(),
        })
        .collect();
    Reading {
        text: copy_style(typed, &text),
        is_typed: normalized == normalize_word(typed),
        entries: entries.into_iter().map(Some).collect(),
    }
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
    capitalize(&word)
}

pub fn capitalize(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |initial| {
        initial.to_uppercase().chain(letters).collect()
    })
}
