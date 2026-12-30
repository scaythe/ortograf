//! Measures how well a correction restores texts. Three measures compare the words
//! with the original: one corrects the texts after their simplification, another
//! corrects them as they are, and the last one corrects each word alone.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;

use crate::simplify::SimplifiedForm;
use crate::tokens::{Token, TokenKind, tokenize};
use crate::words::normalize_word;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Evaluation {
    /// Words of the texts. The words that an apostrophe or a hyphen joins count
    /// as one.
    pub words: usize,
    /// Errors left after the correction of the simplified texts.
    pub errors: WrongReadings,
    /// Errors added by the correction of the original texts.
    pub added_errors: WrongReadings,
    /// Distinct words of the texts.
    pub distinct_words: usize,
    /// Errors added by the correction of each distinct word alone.
    pub isolated_errors: WrongReadings,
}

pub type WrongReadings = HashMap<WrongReading, usize>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WrongReading {
    pub expected: String,
    pub actual: String,
}

/// Compares the words without their capitals. `correct` returns the corrected
/// text of each token.
pub fn evaluate(
    texts: &[String],
    correct: impl Fn(&[Token]) -> Result<Vec<String>>,
) -> Result<Evaluation> {
    let mut evaluation = Evaluation::default();
    for text in texts {
        evaluation.add_text(text, &correct)?;
    }
    evaluation.add_isolated_words(texts, &correct)?;
    Ok(evaluation)
}

impl Evaluation {
    fn add_text(
        &mut self,
        text: &str,
        correct: impl Fn(&[Token]) -> Result<Vec<String>>,
    ) -> Result<()> {
        let tokens = tokenize(text);
        let units = split_units(&tokens);
        let simplified: Vec<String> = units.iter().map(|unit| simplify_unit(unit)).collect();
        let originals: Vec<String> = units.iter().map(|unit| join_texts(unit)).collect();

        self.words += units.iter().filter(|unit| is_word(unit)).count();
        let from_simplified = correct_units(&units, &simplified, &correct)?;
        add_errors(&mut self.errors, &units, &from_simplified);
        let from_originals = correct_units(&units, &originals, &correct)?;
        add_errors(&mut self.added_errors, &units, &from_originals);
        Ok(())
    }

    fn add_isolated_words(
        &mut self,
        texts: &[String],
        correct: impl Fn(&[Token]) -> Result<Vec<String>>,
    ) -> Result<()> {
        let words = list_distinct_words(texts);
        self.distinct_words = words.len();
        for word in &words {
            let tokens = tokenize(word);
            let corrected = correct(&tokens)?.concat();
            add_errors(&mut self.isolated_errors, &[&tokens], &[corrected]);
        }
        Ok(())
    }
}

/// Returns each word once, as the texts first write it.
fn list_distinct_words(texts: &[String]) -> Vec<String> {
    let mut words = BTreeMap::new();
    for text in texts {
        let tokens = tokenize(text);
        for unit in split_units(&tokens)
            .into_iter()
            .filter(|unit| is_word(unit))
        {
            let word = join_texts(unit);
            words.entry(normalize_word(&word)).or_insert(word);
        }
    }
    words.into_values().collect()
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
    SimplifiedForm::of_compound(unit).as_str().to_owned()
}

/// Corrects the typed text of each unit, in the context of the others.
fn correct_units(
    units: &[&[Token]],
    typed: &[String],
    correct: impl Fn(&[Token]) -> Result<Vec<String>>,
) -> Result<Vec<String>> {
    let tokens: Vec<Vec<Token>> = units
        .iter()
        .zip(typed)
        .map(|(unit, typed)| tokenize_unit(unit, typed))
        .collect();
    let mut texts = correct(&tokens.concat())?.into_iter();
    let join_next = |unit: &Vec<Token>| texts.by_ref().take(unit.len()).collect();
    Ok(tokens.iter().map(join_next).collect())
}

/// Splits the typed text of a word. The other units, such as a block of code,
/// keep their token, which depends on the text around it.
fn tokenize_unit<'a>(unit: &[Token<'a>], typed: &'a str) -> Vec<Token<'a>> {
    if is_word(unit) {
        return tokenize(typed);
    }
    unit.to_vec()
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
    use super::*;

    #[test]
    fn evaluate_counts_the_words_that_the_correction_does_not_restore() {
        let restore = |token: &Token| match token.text {
            "ete" => "été".to_owned(),
            "où" => "ou".to_owned(),
            text => text.to_owned(),
        };
        let correct = |tokens: &[Token]| Ok(tokens.iter().map(restore).collect());

        let actual = evaluate(&["Été ou où `où` 12 Ou".to_owned()], correct).unwrap();

        let error = WrongReading {
            expected: "où".to_owned(),
            actual: "ou".to_owned(),
        };
        let expected = Evaluation {
            words: 4,
            errors: HashMap::from([(error.clone(), 1)]),
            added_errors: HashMap::from([(error.clone(), 1)]),
            distinct_words: 3,
            isolated_errors: HashMap::from([(error, 1)]),
        };
        assert_eq!(actual, expected);
    }

    #[test]
    fn evaluate_corrects_each_word_without_the_others() {
        let correct = |tokens: &[Token]| {
            let is_alone = tokens.len() == 1;
            let restore = |token: &Token| match token.text {
                "allé" if is_alone => "allez".to_owned(),
                text => text.to_owned(),
            };
            Ok(tokens.iter().map(restore).collect())
        };

        let actual = evaluate(&["Il est allé là".to_owned()], correct).unwrap();

        let error = WrongReading {
            expected: "allé".to_owned(),
            actual: "allez".to_owned(),
        };
        assert_eq!(actual.added_errors, HashMap::new());
        assert_eq!(actual.isolated_errors, HashMap::from([(error, 1)]));
    }
}
