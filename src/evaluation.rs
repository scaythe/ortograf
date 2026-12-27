//! Measures the correction: simplifies the words of a correct text, corrects
//! them, and compares the result with the original.

use std::collections::HashMap;

use anyhow::Result;

use crate::correction::Corrector;
use crate::model::normalize_word;
use crate::simplify::SimplifiedForm;
use crate::tokens::{Token, TokenKind, tokenize};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Evaluation {
    pub words: usize,
    /// Words that differ from their simplified form.
    pub simplified: usize,
    pub errors: HashMap<WrongReading, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WrongReading {
    pub expected: String,
    pub actual: String,
}

impl Evaluation {
    pub fn count_errors(&self) -> usize {
        self.errors.values().sum()
    }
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
        let original = tokenize(text);
        let simplified: Vec<String> = original.iter().map(simplify_token).collect();
        let typed: Vec<Token> = original
            .iter()
            .zip(&simplified)
            .map(|(token, text)| Token {
                text,
                kind: token.kind,
            })
            .collect();
        let corrected = corrector.correct(&typed)?;

        for ((token, simplified), corrected) in original.iter().zip(&simplified).zip(&corrected) {
            if token.kind == TokenKind::Word {
                self.add_word(token.text, simplified, corrected);
            }
        }
        Ok(())
    }

    fn add_word(&mut self, original: &str, simplified: &str, corrected: &str) {
        let expected = normalize_word(original);
        let actual = normalize_word(corrected);
        self.words += 1;
        if expected != simplified {
            self.simplified += 1;
        }
        if expected != actual {
            *self
                .errors
                .entry(WrongReading { expected, actual })
                .or_default() += 1;
        }
    }
}

fn simplify_token(token: &Token) -> String {
    if token.kind != TokenKind::Word {
        return token.text.to_owned();
    }
    SimplifiedForm::of(&normalize_word(token.text))
        .as_str()
        .to_owned()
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
            simplified: 2,
            errors: HashMap::from([(error, 1)]),
        };
        assert_eq!(actual, expected);
    }
}
