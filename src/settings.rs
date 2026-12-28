//! The settings of the user: their own words and their abbreviations.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::simplify::SimplifiedForm;
use crate::tokens::normalize_word;

/// The settings file, as it is written.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct SettingsFile {
    words: Vec<String>,
    abbreviations: HashMap<String, String>,
}

#[derive(Debug, Default)]
pub struct Settings {
    words: HashMap<String, String>,
    words_by_form: HashMap<SimplifiedForm, String>,
    abbreviations: HashMap<String, String>,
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
        let normalize_key = |(key, value): (String, String)| (normalize_word(&key), value);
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
            abbreviations: file.abbreviations.into_iter().map(normalize_key).collect(),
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

    /// Returns the text that an abbreviation stands for.
    pub fn expand(&self, abbreviation: &str) -> Option<&str> {
        self.abbreviations
            .get(&normalize_word(abbreviation))
            .map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rejects_an_unknown_key() {
        assert!(Settings::parse("word = []").is_err());
    }

    #[test]
    fn read_gives_empty_settings_without_a_file() {
        let settings = Settings::read(Path::new("/nonexistent/config.toml")).unwrap();

        assert_eq!(settings.find_word("git"), None);
    }
}
