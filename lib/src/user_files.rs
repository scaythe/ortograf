//! The model and the settings of the user, in their directories.

use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use anyhow::{Context, Result};
use rusqlite::Connection;

use crate::model::{Model, ModelSources, build_model};
use crate::settings::Settings;

pub fn open_model() -> Result<Model> {
    Model::open(&find_model_path()?)
}

/// Tells whether the user has a model that this version can read.
pub fn has_model() -> Result<bool> {
    Model::exists(&find_model_path()?)
}

/// Builds the model in a temporary file, so that a failure keeps the current
/// one.
pub fn replace_model(sources: &ModelSources) -> Result<()> {
    let path = find_model_path()?;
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
