//! The texts that the commands read and write.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use anyhow::{Context, Result};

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
