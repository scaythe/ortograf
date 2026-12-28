//! Builds the model from the public data.

use std::fs;
use std::path::Path;
use std::process;

use anyhow::{Context, Result};
use ortograf::model::{ModelSources, build_model};
use ortograf::sources::{
    fetch_documentation_sentences, fetch_english_words, fetch_graphemes, fetch_lexicon,
    fetch_sentences,
};
use rusqlite::Connection;

use crate::files::find_model_path;

pub fn build() -> Result<()> {
    let path = find_model_path()?;
    eprintln!("Downloading the data…");
    let sources = ModelSources {
        lexicon: fetch_lexicon()?,
        graphemes: fetch_graphemes()?,
        sentences: [fetch_sentences()?, fetch_documentation_sentences()?].concat(),
        english_words: fetch_english_words()?,
    };
    eprintln!("Building the model…");
    replace_model(&path, &sources)?;
    eprintln!("Model written to {}", path.display());
    Ok(())
}

/// Builds the model in a temporary file, so that a failure keeps the current
/// one.
fn replace_model(path: &Path, sources: &ModelSources) -> Result<()> {
    let directory = path.parent().context("the model has no directory")?;
    fs::create_dir_all(directory)?;
    let temporary = path.with_extension(format!("{}.tmp", process::id()));
    if let Err(error) = write_model(&temporary, sources) {
        fs::remove_file(&temporary).ok();
        return Err(error);
    }
    fs::rename(&temporary, path)?;
    Ok(())
}

fn write_model(path: &Path, sources: &ModelSources) -> Result<()> {
    build_model(Connection::open(path)?, sources)?;
    Ok(())
}
