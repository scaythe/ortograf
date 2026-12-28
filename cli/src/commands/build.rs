//! Builds the model from the public data.

use anyhow::Result;
use ortograf::sources::fetch_model_sources;
use ortograf::user_files::{find_model_path, replace_model};

pub fn build() -> Result<()> {
    eprintln!("Downloading the data…");
    let sources = fetch_model_sources()?;
    eprintln!("Building the model…");
    replace_model(&sources)?;
    eprintln!("Model written to {}", find_model_path()?.display());
    Ok(())
}
