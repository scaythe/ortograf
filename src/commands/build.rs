//! Builds the model from the public data.

use std::fs;
use std::path::Path;
use std::process;

use anyhow::{Context, Result};
use ortograf::model::{Lexicon, build_model};
use ortograf::sources::{fetch_lexicon, fetch_sentences};
use rusqlite::Connection;

use crate::files::find_model_path;

pub fn build() -> Result<()> {
    let path = find_model_path()?;
    eprintln!("Downloading the lexicon and the sentences…");
    let lexicon = fetch_lexicon()?;
    let sentences = fetch_sentences()?;
    eprintln!("Building the model from {} sentences…", sentences.len());
    replace_model(&path, &sentences, &lexicon)?;
    eprintln!("Model written to {}", path.display());
    Ok(())
}

/// Builds the model in a temporary file, so that a failure keeps the current
/// one.
fn replace_model(path: &Path, sentences: &[String], lexicon: &Lexicon) -> Result<()> {
    let directory = path.parent().context("the model has no directory")?;
    fs::create_dir_all(directory)?;
    let temporary = path.with_extension(format!("{}.tmp", process::id()));
    if let Err(error) = write_model(&temporary, sentences, lexicon) {
        fs::remove_file(&temporary).ok();
        return Err(error);
    }
    fs::rename(&temporary, path)?;
    Ok(())
}

fn write_model(path: &Path, sentences: &[String], lexicon: &Lexicon) -> Result<()> {
    build_model(Connection::open(path)?, sentences, lexicon)?;
    Ok(())
}
