//! The known words: the French ones, by their text and by their simplified form,
//! and the English ones, by their text.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};

use crate::pronunciation::Pronunciation;
use crate::simplify::SimplifiedForm;

/// The texts of the words are in lowercase, with straight apostrophes.
pub struct Dictionary<'a> {
    connection: &'a Connection,
}

impl<'a> Dictionary<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// Tells whether a French word is known.
    pub fn contains(&self, word: &str) -> Result<bool> {
        let mut query = self
            .connection
            .prepare_cached("SELECT 1 FROM entries WHERE text = ?")?;
        Ok(query.exists([word])?)
    }

    /// Tells whether a word takes a capital inside a sentence.
    pub fn is_name(&self, word: &str) -> Result<bool> {
        let mut query = self
            .connection
            .prepare_cached("SELECT is_name FROM entries WHERE text = ?")?;
        let is_name = query.query_row([word], |row| row.get(0)).optional()?;
        Ok(is_name.unwrap_or(false))
    }

    /// Returns the French words that have this simplified form.
    pub fn find_words(&self, form: &SimplifiedForm) -> Result<Vec<String>> {
        self.find_texts(
            "SELECT text FROM entries WHERE form = ? ORDER BY id",
            form.as_str(),
        )
    }

    /// Returns the compounds, such as "peut-être", whose words written together
    /// have this simplified form.
    pub fn find_compounds(&self, form: &SimplifiedForm) -> Result<Vec<String>> {
        self.find_texts(
            "SELECT text FROM compounds WHERE form = ? ORDER BY text",
            form.as_str(),
        )
    }

    /// Returns the expressions of several words separated by spaces, such as
    /// "a priori", that have this simplified form. The most frequent comes first.
    pub fn find_expressions(&self, form: &SimplifiedForm) -> Result<Vec<String>> {
        self.find_texts(
            "SELECT text FROM expressions WHERE form = ? ORDER BY frequency DESC, text",
            form.as_str(),
        )
    }

    pub fn find_by_pronunciation(&self, pronunciation: &Pronunciation) -> Result<Vec<String>> {
        self.find_texts(
            "SELECT text FROM pronunciations WHERE pronunciation = ? ORDER BY text",
            pronunciation.as_str(),
        )
    }

    /// Returns the infinitives of the verbs that a word is a form of.
    pub fn find_infinitives(&self, word: &str) -> Result<Vec<String>> {
        self.find_texts(
            "SELECT infinitive AS text FROM verb_forms WHERE text = ? ORDER BY infinitive",
            word,
        )
    }

    /// Returns the other forms of the same verb that sound like this one, but that
    /// are not only another agreement of it.
    pub fn find_verb_homophones(&self, word: &str) -> Result<Vec<String>> {
        self.find_texts(
            "SELECT other AS text FROM verb_homophones WHERE text = ? ORDER BY other",
            word,
        )
    }

    /// Returns the probability of a word in English texts, if it is known there.
    pub fn find_english_probability(&self, word: &str) -> Result<Option<f64>> {
        let mut query = self
            .connection
            .prepare_cached("SELECT probability FROM english_words WHERE text = ?")?;
        Ok(query.query_row([word], |row| row.get(0)).optional()?)
    }

    fn find_texts(&self, sql: &str, key: &str) -> Result<Vec<String>> {
        let mut query = self.connection.prepare_cached(sql)?;
        let texts = query.query_map([key], |row| row.get("text"))?;
        Ok(texts.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::{build, build_with_english};

    #[test]
    fn find_words_returns_the_words_of_the_lexicon_and_of_the_sentences() {
        let model = build(&["Où ?", "où", "où"], &[("ou", 1.0)]);

        let actual = model
            .dictionary()
            .find_words(&SimplifiedForm::of("ou"))
            .unwrap();

        assert_eq!(actual, ["où", "ou"]);
    }

    #[test]
    fn contains_ignores_a_rare_word_that_the_lexicon_lacks() {
        let model = build(&["xyzzy", "xyzzy"], &[("être", 1.0)]);

        assert!(!model.dictionary().contains("xyzzy").unwrap());
    }

    #[test]
    fn contains_ignores_a_misspelled_word() {
        let model = build(&["etre á García"; 4], &[("être", 1.0), ("à", 1.0)]);

        for (word, expected) in [
            ("être", true),
            ("etre", false),
            ("á", false),
            ("garcía", true),
        ] {
            assert_eq!(
                model.dictionary().contains(word).unwrap(),
                expected,
                "{word}"
            );
        }
    }

    #[test]
    fn find_expressions_sorts_the_expressions_by_frequency() {
        let lexicon = [("à priori", 1.0), ("a priori", 2.0), ("priori", 3.0)];
        let model = build(&["Oui."], &lexicon);
        let form = SimplifiedForm::of_expression(["a", "priori"]);

        let actual = model.dictionary().find_expressions(&form).unwrap();

        assert_eq!(actual, ["a priori", "à priori"]);
    }

    #[test]
    fn find_expressions_ignores_the_ones_that_a_hyphen_can_join() {
        let lexicon = [
            ("week end", 1.0),
            ("week-end", 2.0),
            ("champs élysées", 1.0),
        ];
        let model = build(&["champs-élysées"; 3], &lexicon);

        for words in [["week", "end"], ["champs", "élysées"]] {
            let form = SimplifiedForm::of_expression(words);

            let actual = model.dictionary().find_expressions(&form).unwrap();

            assert!(actual.is_empty(), "{words:?}");
        }
    }

    #[test]
    fn find_compounds_returns_the_compounds_of_the_lexicon_and_of_the_sentences() {
        let model = build(&["est-ce", "est-ce", "est-ce"], &[("aujourd'hui", 1.0)]);

        for (typed, expected) in [("estce", "est-ce"), ("aujourdui", "aujourd'hui")] {
            let actual = model
                .dictionary()
                .find_compounds(&SimplifiedForm::of(typed))
                .unwrap();

            assert_eq!(actual, [expected]);
        }
    }

    #[test]
    fn find_english_probability_ignores_a_rare_word() {
        let model = build_with_english(
            &["Oui."],
            &[("oui", 1.0)],
            &[("layer", 300), ("teh", 99), ("the", 201)],
        );

        for (word, expected) in [("layer", Some(0.5)), ("teh", None), ("xyzzy", None)] {
            let actual = model.dictionary().find_english_probability(word).unwrap();

            assert_eq!(actual, expected, "{word}");
        }
    }

    #[test]
    fn is_name_follows_the_capitals_inside_the_sentences() {
        let model = build(
            &["à Paris", "à Paris", "à Paris", "Mer", "Mer", "Mer"],
            &[("mer", 1.0)],
        );

        for (word, expected) in [("paris", true), ("mer", false), ("xyzzy", false)] {
            let actual = model.dictionary().is_name(word).unwrap();

            assert_eq!(actual, expected, "{word}");
        }
    }
}
