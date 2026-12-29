//! The settings of the user: their own words, their abbreviations and how they
//! type.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use crate::deviations::PossibleDeviations;
use crate::simplify::SimplifiedForm;
use crate::words::normalize_word;

/// The settings file, as it is written.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct SettingsFile {
    words: Vec<String>,
    abbreviations: HashMap<String, Expansion>,
    typing: PossibleDeviations,
}

/// What an abbreviation stands for, as the settings file writes it.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Expansion {
    Text(String),
    Texts(Vec<String>),
}

#[derive(Debug, Default)]
pub struct Settings {
    words: HashMap<String, String>,
    words_by_form: HashMap<SimplifiedForm, String>,
    abbreviations: HashMap<String, Vec<String>>,
    possible_deviations: PossibleDeviations,
}

impl Settings {
    /// Reads the settings file. A missing file gives empty settings.
    pub fn read(path: &Path) -> Result<Self> {
        let content = match fs::read_to_string(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            content => content.with_context(|| format!("cannot read {}", path.display()))?,
        };
        Self::parse(&content).with_context(|| format!("invalid settings in {}", path.display()))
    }

    pub fn parse(content: &str) -> Result<Self> {
        let file: SettingsFile = toml::from_str(content)?;
        Ok(Self {
            words_by_form: file
                .words
                .iter()
                .map(|w| (SimplifiedForm::of(w), w.clone()))
                .collect(),
            words: file
                .words
                .into_iter()
                .map(|w| (normalize_word(&w), w))
                .collect(),
            abbreviations: file
                .abbreviations
                .into_iter()
                .map(parse_abbreviation)
                .collect::<Result<_>>()?,
            possible_deviations: file.typing,
        })
    }

    /// Finds a word of the user that differs from this one at most by its
    /// capitals.
    pub fn find_word(&self, word: &str) -> Option<&str> {
        self.words.get(&normalize_word(word)).map(String::as_str)
    }

    pub fn find_word_by_form(&self, form: &SimplifiedForm) -> Option<&str> {
        self.words_by_form.get(form).map(String::as_str)
    }

    pub fn possible_deviations(&self) -> &PossibleDeviations {
        &self.possible_deviations
    }

    /// Returns the texts that an abbreviation can stand for. There is at least
    /// one.
    pub fn expand(&self, abbreviation: &str) -> Option<&[String]> {
        self.abbreviations
            .get(&normalize_word(abbreviation))
            .map(Vec::as_slice)
    }
}

fn parse_abbreviation(
    (abbreviation, expansion): (String, Expansion),
) -> Result<(String, Vec<String>)> {
    let texts = expansion.into_texts();
    ensure!(
        !texts.is_empty(),
        "the abbreviation \"{abbreviation}\" has no text"
    );
    Ok((normalize_word(&abbreviation), texts))
}

impl Expansion {
    fn into_texts(self) -> Vec<String> {
        match self {
            Self::Text(text) => vec![text],
            Self::Texts(texts) => texts,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rejects_an_unknown_key() {
        for content in ["word = []", "[typing]\nsound = false"] {
            assert!(Settings::parse(content).is_err(), "{content}");
        }
    }

    #[test]
    fn parse_rejects_an_abbreviation_without_text() {
        assert!(Settings::parse("[abbreviations]\ndl = []").is_err());
    }

    #[test]
    fn parse_only_excludes_the_given_deviations() {
        let settings = Settings::parse("[typing]\nwritten_by_sound = false").unwrap();

        let possible = settings.possible_deviations();
        assert!(!possible.written_by_sound);
        assert!(possible.missing_accents);
        assert!(possible.simplified_by_rules);
        assert!(possible.mixed_verb_endings);
    }

    #[test]
    fn read_gives_empty_settings_without_a_file() {
        let settings = Settings::read(Path::new("/nonexistent/config.toml")).unwrap();

        assert_eq!(settings.find_word("git"), None);
    }
}
