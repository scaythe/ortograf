//! The `ortograf` command.

mod commands;
mod files;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use ortograf::output::Format;

use commands::build::build;
use commands::correct::{correct, correct_with_changes};
use commands::evaluate::evaluate;

/// Restores the standard spelling of French typed in a simplified spelling.
#[derive(Parser)]
#[command(version)]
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
        #[arg(long, value_enum, default_value_t = Format::Markdown)]
        format: Format,
        /// Lists the changed words and the doubtful ones on the standard error.
        #[arg(long)]
        changes: bool,
    },
    /// Corrects correct texts, simplified or not, and counts the wrong words.
    Evaluate {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
}

fn main() -> Result<()> {
    match Arguments::parse().command {
        Command::Build => build(),
        Command::Correct {
            file,
            format,
            changes,
        } if changes => correct_with_changes(file.as_deref(), format),
        Command::Correct { file, format, .. } => correct(file.as_deref(), format),
        Command::Evaluate { files } => evaluate(&files),
    }
}
