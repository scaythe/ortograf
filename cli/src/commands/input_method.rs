//! Installs the input method.

use std::env;
use std::path::{Path, PathBuf, absolute};

use anyhow::{Context, Result};

/// Installs the input method that this program runs with some arguments.
pub fn install_input_method(arguments: &[&str]) -> Result<()> {
    ortograf_input_method::install(&find_command()?, arguments)?;
    println!("{}", ortograf_input_method::NEXT_STEP);
    Ok(())
}

/// Returns the path of this program as the user reaches it. It can be a link that
/// each update changes, so the program that it points to must not replace it.
fn find_command() -> Result<PathBuf> {
    let typed = env::args_os().next().context("the command has no name")?;
    let typed = Path::new(&typed);
    if typed.components().count() > 1 {
        return Ok(absolute(typed)?);
    }
    let path = env::var_os("PATH").context("PATH is not set")?;
    env::split_paths(&path)
        .map(|directory| directory.join(typed))
        .find(|command| command.is_file())
        .with_context(|| format!("{} is not in PATH", typed.display()))
}
