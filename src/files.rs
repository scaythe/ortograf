//! The files of the user, and the texts that the commands read and write.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use ortograf::model::Model;
use ortograf::settings::Settings;

pub fn open_model() -> Result<Model> {
    Model::open(&find_model_path()?)
}

pub fn read_settings() -> Result<Settings> {
    Settings::read(&find_settings_path()?)
}

pub fn find_model_path() -> Result<PathBuf> {
    let data = dirs::data_dir().context("no data directory for this user")?;
    Ok(data.join("ortograf/model.sqlite"))
}

fn find_settings_path() -> Result<PathBuf> {
    let configuration = dirs::config_dir().context("no configuration directory for this user")?;
    Ok(configuration.join("ortograf/config.toml"))
}

/// Reads a file, or the standard input without one.
pub fn read_input(file: Option<&Path>) -> Result<String> {
    match file {
        Some(path) => read_text(path),
        None => Ok(io::read_to_string(io::stdin())?),
    }
}

pub fn read_text(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))
}

/// Writes a text to the standard output.
pub fn write_output(text: &str) -> Result<()> {
    let mut output = io::stdout();
    output.write_all(text.as_bytes())?;
    // The output keeps a last line without line break until then, and a message on
    // the standard error would come before it.
    output.flush()?;
    Ok(())
}
