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
use commands::input_method::install_input_method;
use commands::readings::list_readings;

#[derive(Parser)]
#[command(name = "ortograf", version = ortograf::VERSION, about = ortograf::DESCRIPTION)]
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
    /// Corrects a text while it is typed in another application.
    #[command(subcommand)]
    InputMethod(InputMethodCommand),
}

#[derive(Subcommand)]
enum InputMethodCommand {
    /// Declares the input method to IBus, for the current user of GNOME.
    Install,
    /// Answers the system, which starts this command itself.
    Run,
}

/// The arguments of [`InputMethodCommand::Run`].
const RUN_INPUT_METHOD: [&str; 2] = ["input-method", "run"];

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
        Command::InputMethod(InputMethodCommand::Install) => {
            install_input_method(&RUN_INPUT_METHOD)
        }
        Command::InputMethod(InputMethodCommand::Run) => ortograf_input_method::run(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_input_method_is_a_command() {
        let arguments = ["ortograf"].into_iter().chain(RUN_INPUT_METHOD);

        let actual = Arguments::try_parse_from(arguments).unwrap().command;

        assert!(matches!(
            actual,
            Command::InputMethod(InputMethodCommand::Run)
        ));
    }
}
