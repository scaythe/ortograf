//! The `ortograf` command.

mod commands;
mod files;

use std::io::{self, ErrorKind};
use std::path::PathBuf;

use anyhow::{Error, Result};
use clap::{Parser, Subcommand, ValueEnum};
use ortograf::output::Format;

use commands::build::build;
use commands::correct::{correct, correct_with_changes};
use commands::evaluate::evaluate;
use commands::readings::list_readings;

/// The version given to the compilation, which only the releases have.
const VERSION: &str = match option_env!("ORTOGRAF_VERSION") {
    Some(version) => version,
    None => "development",
};

/// Restores the standard spelling of French typed in a simplified spelling.
#[derive(Parser)]
#[command(name = "ortograf", version = VERSION)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Downloads the public data, and builds the model from it.
    Build,
    /// Corrects a text, and writes the result to the standard output.
    Correct {
        /// Text to correct, the standard input by default.
        file: Option<PathBuf>,
        /// Format of the result.
        #[arg(long, value_enum, default_value_t = OutputFormat::Markdown)]
        format: OutputFormat,
        /// Lists the changed words and the doubtful ones on the standard error.
        #[arg(long)]
        changes: bool,
    },
    /// Lists the possible readings of each part of a text, as lines of JSON.
    Readings {
        /// Text to read, the standard input by default.
        file: Option<PathBuf>,
    },
    /// Measures how well the correction restores a text, which is the reference.
    Evaluate {
        /// Texts to restore, the standard input by default.
        files: Vec<PathBuf>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum OutputFormat {
    /// Closes the marks of italics and of code.
    Markdown,
    /// Converts the Markdown text into HTML.
    Html,
    /// Removes the marks of italics and of code.
    Text,
}

impl From<OutputFormat> for Format {
    fn from(format: OutputFormat) -> Self {
        match format {
            OutputFormat::Markdown => Self::Markdown,
            OutputFormat::Html => Self::Html,
            OutputFormat::Text => Self::Text,
        }
    }
}

fn main() -> Result<()> {
    match run(Arguments::parse().command) {
        Err(error) if is_closed_output(&error) => Ok(()),
        result => result,
    }
}

/// Tells whether the program that reads the output has stopped, as "head" does
/// after its last line.
fn is_closed_output(error: &Error) -> bool {
    let error = error.downcast_ref::<io::Error>();
    error.is_some_and(|error| error.kind() == ErrorKind::BrokenPipe)
}

fn run(command: Command) -> Result<()> {
    match command {
        Command::Build => build(),
        Command::Correct {
            file,
            format,
            changes,
        } if changes => correct_with_changes(file.as_deref(), format.into()),
        Command::Correct { file, format, .. } => correct(file.as_deref(), format.into()),
        Command::Readings { file } => list_readings(file.as_deref()),
        Command::Evaluate { files } => evaluate(&files),
    }
}
