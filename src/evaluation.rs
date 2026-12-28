//! Measures the correction on correct texts. Two measures compare the words with
//! the original: one corrects the texts after their simplification, the other
//! corrects them as they are.

use std::collections::HashMap;

use anyhow::Result;

use crate::correction::Corrector;
use crate::model::simplify_compound;
use crate::tokens::{Token, TokenKind, normalize_word, tokenize};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Evaluation {
    /// Words of the texts. The words that an apostrophe or a hyphen joins count
    /// as one.
    pub words: usize,
    /// Errors left after the correction of the simplified texts.
    pub errors: WrongReadings,
    /// Errors added by the correction of the original texts.
    pub added_errors: WrongReadings,
}

pub type WrongReadings = HashMap<WrongReading, usize>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WrongReading {
    pub expected: String,
    pub actual: String,
}

/// Compares the words without their capitals.
pub fn evaluate(corrector: &Corrector, texts: &[String]) -> Result<Evaluation> {
    let mut evaluation = Evaluation::default();
    for text in texts {
        evaluation.add_text(corrector, text)?;
    }
    Ok(evaluation)
}

impl Evaluation {
    fn add_text(&mut self, corrector: &Corrector, text: &str) -> Result<()> {
        let tokens = tokenize(text);
        let units = split_units(&tokens);
        let simplified: Vec<String> = units.iter().map(|unit| simplify_unit(unit)).collect();
        let originals: Vec<String> = units.iter().map(|unit| join_texts(unit)).collect();
        let from_simplified = correct(corrector, &units, &simplified)?;
        let from_originals = correct(corrector, &units, &originals)?;

        self.words += units.iter().filter(|unit| is_word(unit)).count();
        add_errors(&mut self.errors, &units, &from_simplified);
        add_errors(&mut self.added_errors, &units, &from_originals);
        Ok(())
    }
}

/// Groups the words that an apostrophe or a hyphen joins. The other tokens are
/// alone.
fn split_units<'a>(tokens: &'a [Token<'a>]) -> Vec<&'a [Token<'a>]> {
    tokens
        .chunk_by(|token, next| token.is_word_or_hyphen() && next.is_word_or_hyphen())
        .collect()
}

fn is_word(unit: &[Token]) -> bool {
    unit.iter().any(|token| token.kind == TokenKind::Word)
}

fn join_texts(unit: &[Token]) -> String {
    unit.iter().map(|token| token.text).collect()
}

fn simplify_unit(unit: &[Token]) -> String {
    if !is_word(unit) {
        return join_texts(unit);
    }
    simplify_compound(unit).as_str().to_owned()
}

/// Corrects the typed text of each unit, in the context of the others.
fn correct(corrector: &Corrector, units: &[&[Token]], typed: &[String]) -> Result<Vec<String>> {
    let tokens: Vec<Vec<Token>> = units
        .iter()
        .zip(typed)
        .map(|(unit, typed)| {
            if is_word(unit) {
                tokenize(typed)
            } else {
                unit.to_vec()
            }
        })
        .collect();
    let mut texts = corrector.correct(&tokens.concat())?.into_iter();
    let join_next = |unit: &Vec<Token>| texts.by_ref().take(unit.len()).collect();
    Ok(tokens.iter().map(join_next).collect())
}

fn add_errors(errors: &mut WrongReadings, units: &[&[Token]], corrected: &[String]) {
    for (unit, corrected) in units
        .iter()
        .zip(corrected)
        .filter(|(unit, _)| is_word(unit))
    {
        let expected = normalize_word(&join_texts(unit));
        let actual = normalize_word(corrected);
        if expected != actual {
            *errors.entry(WrongReading { expected, actual }).or_default() += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::model::{Lexicon, build_model};
    use crate::settings::Settings;

    #[test]
    fn evaluate_counts_the_words_that_the_correction_does_not_restore() {
        let lexicon = Lexicon::from([("été".to_owned(), 1.0), ("ou".to_owned(), 1.0)]);
        let connection = Connection::open_in_memory().unwrap();
        let model = build_model(connection, &["Ici.".to_owned()], &lexicon).unwrap();
        let settings = Settings::default();
        let corrector = Corrector::new(&model, &settings);

        let actual = evaluate(&corrector, &["Été ou où `où` 12".to_owned()]).unwrap();

        let error = WrongReading {
            expected: "où".to_owned(),
            actual: "ou".to_owned(),
        };
        let expected = Evaluation {
            words: 3,
            errors: HashMap::from([(error.clone(), 1)]),
            added_errors: HashMap::from([(error, 1)]),
        };
        assert_eq!(actual, expected);
    }
}
