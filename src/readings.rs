//! Lists the possible readings of each token of a text. The result only depends
//! on the text, on the dictionary and on the settings.

use std::collections::HashSet;

use anyhow::Result;

use crate::dictionary::Dictionary;
use crate::settings::Settings;
use crate::simplify::{SimplifiedForm, VOWELS};
use crate::tokens::{ELIDED_WORDS, HYPHEN, Token, TokenKind, tokenize};
use crate::words::{capitalize, copy_style, normalize_word};

const SINGLE_SPACE: &str = " ";

/// A token with its readings. There is at least one, and a single one is
/// certain.
pub struct TokenReadings<'a> {
    pub token: Token<'a>,
    pub readings: Vec<Reading>,
}

/// A possible text for a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub text: String,
    pub parts: Vec<Part>,
    /// Tells whether this text is the typed one, apart from capitals, and is
    /// correct in itself.
    pub is_typed: bool,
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
    settings: &Settings,
) -> Result<Vec<TokenReadings<'a>>> {
    let finder = ReadingFinder {
        dictionary,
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
            return Ok(vec![self.write_reading(typed, &normalize_word(typed))?]);
        }
        self.read_form(typed, &SimplifiedForm::of(typed))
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
        let mut readings = self.read_form(typed, &form)?;
        readings.push(keep(typed));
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
            .map(|text| self.write_reading(typed, text))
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
            .map(|text| format!("{elided}'{text}"))
            .collect())
    }

    fn find_texts(&self, form: &SimplifiedForm) -> Result<Vec<String>> {
        let mut texts = self.dictionary.find_words(form)?;
        texts.extend(self.dictionary.find_compounds(form)?);
        Ok(texts)
    }

    /// Writes a text of the dictionary with the capitals of its names, and in the
    /// style of the typed word.
    fn write_reading(&self, typed: &str, text: &str) -> Result<Reading> {
        let words: String = tokenize(text)
            .iter()
            .map(|token| self.write_word(token.text))
            .collect::<Result<_>>()?;
        Ok(Reading {
            is_typed: text == normalize_word(typed),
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

/// Tells whether the word before this one can be elided. An h prevents it in
/// some words, which the dictionary does not tell.
fn allows_elision(word: &str) -> bool {
    let form = SimplifiedForm::of(word);
    word.starts_with('h') || form.as_str().starts_with(|letter| VOWELS.contains(letter))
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
        is_typed: false,
    }
}

fn keep_verbatim(text: &str) -> Reading {
    Reading {
        text: text.to_owned(),
        parts: vec![Part::Verbatim],
        is_typed: false,
    }
}

fn keep_space(text: &str) -> Reading {
    Reading {
        text: text.to_owned(),
        parts: vec![],
        is_typed: true,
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
            let actual =
                find_readings(&tokenize(typed), &model.dictionary(), &Settings::default()).unwrap();

            let [token] = &actual[..] else {
                panic!("several tokens in {typed}");
            };
            let texts: Vec<_> = token.readings.iter().map(|reading| &reading.text).collect();
            assert_eq!(texts, expected);
        }
    }
}
