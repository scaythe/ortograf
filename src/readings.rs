//! Lists the possible readings of each token of a text. The result only depends
//! on the text, on the model and on the settings.

use std::collections::HashSet;

use anyhow::Result;

use crate::dictionary::Dictionary;
use crate::pronouncer::Pronouncer;
use crate::pronunciation::{SimilarText, find_by_pronunciation};
use crate::settings::Settings;
use crate::simplify::SimplifiedForm;
use crate::spelling::find_by_spelling;
use crate::tokens::{HYPHEN, Token, TokenKind, tokenize};
use crate::words::{capitalize, copy_style, normalize_word};

const SINGLE_SPACE: &str = " ";

/// A token with its readings. There is at least one, and a single one is
/// certain.
pub struct TokenReadings<'a> {
    pub token: Token<'a>,
    pub readings: Vec<Reading>,
}

/// A possible text for a token.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub text: String,
    pub parts: Vec<Part>,
    pub origin: Origin,
}

/// Where a reading comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Origin {
    /// The typed text, apart from capitals. It is correct in itself.
    Typed,
    /// The typed text, which is unknown or not to be corrected, or a text of the
    /// settings.
    Kept,
    /// A text with the simplified spelling of the typed one.
    Spelling,
    /// A text that sounds like the typed one, with the probability that the typed
    /// one is pronounced so.
    Pronunciation { probability: f64 },
}

/// A part of a reading. "l'homme" has two of them. A space has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// A word or a punctuation mark, as `normalize_word` writes it.
    Text(String),
    /// A text that is not to be corrected.
    Verbatim,
}

pub fn find_readings<'a>(
    tokens: &[Token<'a>],
    dictionary: &Dictionary,
    pronouncer: &Pronouncer,
    settings: &Settings,
) -> Result<Vec<TokenReadings<'a>>> {
    let finder = ReadingFinder {
        dictionary,
        pronouncer,
        settings,
        foreign_words: find_foreign_words(tokens),
    };
    let mut readings = Vec::with_capacity(tokens.len());
    for sentence in tokens.split_inclusive(Token::ends_sentence) {
        readings.extend(finder.read_sentence(sentence)?);
    }
    Ok(readings)
}

/// Returns the words marked by a single underscore, which are foreign in the
/// whole text.
fn find_foreign_words(tokens: &[Token]) -> HashSet<String> {
    tokens
        .iter()
        .filter(|token| token.kind == TokenKind::Italic && token.is_marked_once())
        .map(|token| normalize_word(token.content()))
        .collect()
}

struct ReadingFinder<'a> {
    dictionary: &'a Dictionary<'a>,
    pronouncer: &'a Pronouncer<'a>,
    settings: &'a Settings,
    foreign_words: HashSet<String>,
}

impl ReadingFinder<'_> {
    fn read_sentence<'t>(&self, sentence: &[Token<'t>]) -> Result<Vec<TokenReadings<'t>>> {
        let first_word = sentence
            .iter()
            .position(|token| token.kind == TokenKind::Word);
        let read = |(index, token): (usize, &Token<'t>)| {
            let readings = match token.kind {
                TokenKind::Space => self.read_space(sentence, index)?,
                TokenKind::Word => self.read_word(token.text, Some(index) == first_word)?,
                TokenKind::Mark => vec![keep(token.text)],
                TokenKind::Verbatim | TokenKind::Italic | TokenKind::Code => {
                    vec![keep_verbatim(token.text)]
                }
            };
            let token = *token;
            Ok(TokenReadings { token, readings })
        };
        sentence.iter().enumerate().map(read).collect()
    }

    /// A space between two words can stand for the hyphen of a compound.
    fn read_space(&self, sentence: &[Token], index: usize) -> Result<Vec<Reading>> {
        let space = keep_space(sentence[index].text);
        let around = &sentence[index.saturating_sub(1)..sentence.len().min(index + 2)];
        if self.can_be_compound(around)? {
            return Ok(vec![space, keep(HYPHEN)]);
        }
        Ok(vec![space])
    }

    /// Tells whether these tokens are two words, separated by a space, that a
    /// hyphen can join.
    fn can_be_compound(&self, tokens: &[Token]) -> Result<bool> {
        let [before, space, after] = tokens else {
            return Ok(false);
        };
        let are_words = before.kind == TokenKind::Word && after.kind == TokenKind::Word;
        if !are_words || space.text != SINGLE_SPACE {
            return Ok(false);
        }
        let form = SimplifiedForm::of_compound(tokens);
        Ok(!self.dictionary.find_compounds(&form)?.is_empty())
    }

    fn read_word(&self, typed: &str, starts_sentence: bool) -> Result<Vec<Reading>> {
        if let Some(imposed) = self.find_imposed_reading(typed) {
            return Ok(vec![imposed]);
        }
        if !self.dictionary.contains(&normalize_word(typed))? {
            return self.read_unknown_word(typed);
        }
        if is_certain(typed, starts_sentence) {
            return Ok(vec![self.write_reading(
                typed,
                &normalize_word(typed),
                Origin::Typed,
            )?]);
        }
        let texts = find_by_spelling(typed, self.dictionary)?;
        self.read_texts(typed, &texts)
    }

    /// Returns the reading that the marked words of the text or the settings
    /// impose.
    fn find_imposed_reading(&self, typed: &str) -> Option<Reading> {
        if self.foreign_words.contains(&normalize_word(typed)) {
            return Some(keep_verbatim(typed));
        }
        let text = self
            .settings
            .expand(typed)
            .or_else(|| self.settings.find_word(typed))?;
        Some(keep(&copy_style(typed, text)))
    }

    fn read_unknown_word(&self, typed: &str) -> Result<Vec<Reading>> {
        if typed.chars().count() == 1 {
            return Ok(vec![keep(typed)]);
        }
        let form = SimplifiedForm::of(typed);
        if let Some(word) = self.settings.find_word_by_form(&form) {
            return Ok(vec![keep(&copy_style(typed, word))]);
        }
        let mut readings = self.read_similar_words(typed)?;
        readings.push(keep(typed));
        Ok(readings)
    }

    /// Returns the readings of an unknown word. Many words can sound like it, so
    /// its spelling comes first.
    fn read_similar_words(&self, typed: &str) -> Result<Vec<Reading>> {
        let texts = find_by_spelling(typed, self.dictionary)?;
        if texts.is_empty() {
            return self.read_by_pronunciation(typed);
        }
        self.read_texts(typed, &texts)
    }

    /// Reads the typed word as each of the texts that have its simplified
    /// spelling.
    fn read_texts(&self, typed: &str, texts: &[String]) -> Result<Vec<Reading>> {
        let read = |text: &String| self.write_reading(typed, text, Origin::Spelling);
        texts.iter().map(read).collect()
    }

    fn read_by_pronunciation(&self, typed: &str) -> Result<Vec<Reading>> {
        let read = |similar: &SimilarText| {
            let probability = similar.probability;
            self.write_reading(typed, &similar.text, Origin::Pronunciation { probability })
        };
        let texts = find_by_pronunciation(typed, self.dictionary, self.pronouncer)?;
        texts.iter().map(read).collect()
    }

    /// Writes a text of the dictionary with the capitals of its names, and in the
    /// style of the typed word.
    fn write_reading(&self, typed: &str, text: &str, origin: Origin) -> Result<Reading> {
        let words: String = tokenize(text)
            .iter()
            .map(|token| self.write_word(token.text))
            .collect::<Result<_>>()?;
        let is_typed = text == normalize_word(typed);
        Ok(Reading {
            origin: if is_typed { Origin::Typed } else { origin },
            ..keep(&copy_style(typed, &words))
        })
    }

    fn write_word(&self, word: &str) -> Result<String> {
        if self.dictionary.is_name(word)? {
            return Ok(capitalize(word));
        }
        Ok(word.to_owned())
    }
}

/// Tells whether a known word can only be itself: it has letters that its
/// simplified form lacks, or a capital inside a sentence, as a name has.
fn is_certain(typed: &str, starts_sentence: bool) -> bool {
    let has_more_letters = SimplifiedForm::of(typed).as_str() != normalize_word(typed);
    has_more_letters || (typed.starts_with(char::is_uppercase) && !starts_sentence)
}

/// Reads a text as it is.
fn keep(text: &str) -> Reading {
    let parts = tokenize(text)
        .iter()
        .filter(|token| !token.is_space())
        .map(|token| Part::Text(normalize_word(token.text)))
        .collect();
    Reading {
        text: text.to_owned(),
        parts,
        origin: Origin::Kept,
    }
}

fn keep_verbatim(text: &str) -> Reading {
    Reading {
        text: text.to_owned(),
        parts: vec![Part::Verbatim],
        origin: Origin::Kept,
    }
}

fn keep_space(text: &str) -> Reading {
    Reading {
        text: text.to_owned(),
        parts: vec![],
        origin: Origin::Typed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::build;

    #[test]
    fn find_readings_lists_what_each_token_can_stand_for() {
        let words = ["passe", "passé", "homme", "peut-être", "où", "ou"];
        let model = build(&["Oui."], &words.map(|word| (word, 1.0)));
        let cases: [(&str, &[&str]); 8] = [
            ("passe", &["passe", "passé"]),
            ("passé", &["passé"]),
            ("lome", &["l'homme", "lome"]),
            ("peutetre", &["peut-être", "peutetre"]),
            ("ou", &["ou", "où"]),
            ("où", &["où"]),
            ("_ou", &["_ou"]),
            ("12", &["12"]),
        ];

        for (typed, expected) in cases {
            let actual = find_readings(
                &tokenize(typed),
                &model.dictionary(),
                &model.pronouncer(),
                &Settings::default(),
            )
            .unwrap();

            let [token] = &actual[..] else {
                panic!("several tokens in {typed}");
            };
            let texts: Vec<_> = token.readings.iter().map(|reading| &reading.text).collect();
            assert_eq!(texts, expected);
        }
    }
}
