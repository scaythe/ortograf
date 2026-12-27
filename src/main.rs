mod correction;
mod evaluation;
mod model;
mod settings;
mod simplify;
mod sources;
mod tokens;

use std::cmp::Reverse;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use rusqlite::Connection;

use correction::Corrector;
use evaluation::Evaluation;
use model::{LanguageModel, build_model};
use settings::Settings;
use tokens::{Token, tokenize};

const SHOWN_ERRORS: usize = 20;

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
        /// Lists the changed words on the standard error.
        #[arg(long)]
        changes: bool,
    },
    /// Simplifies correct texts, corrects them, and counts the wrong words.
    Evaluate {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
}

fn main() -> Result<()> {
    match Arguments::parse().command {
        Command::Build => build(),
        Command::Correct { file, changes } => correct(file.as_deref(), changes),
        Command::Evaluate { files } => evaluate(&files),
    }
}

/// Builds the model in a temporary file, so that a failure keeps the current
/// one.
fn build() -> Result<()> {
    let path = find_model_path()?;
    let directory = path.parent().context("the model has no directory")?;
    fs::create_dir_all(directory)?;
    let temporary = path.with_extension(format!("{}.tmp", process::id()));

    eprintln!("Downloading the lexicon and the sentences…");
    let lexicon = sources::fetch_lexicon()?;
    let sentences = sources::fetch_sentences()?;
    eprintln!("Building the model from {} sentences…", sentences.len());
    let result = Connection::open(&temporary)
        .map_err(anyhow::Error::from)
        .and_then(|connection| build_model(connection, &sentences, &lexicon));
    if let Err(error) = result {
        fs::remove_file(&temporary).ok();
        return Err(error);
    }
    fs::rename(&temporary, &path)?;
    eprintln!("Model written to {}", path.display());
    Ok(())
}

fn correct(file: Option<&Path>, lists_changes: bool) -> Result<()> {
    let text = match file {
        Some(path) => read_text(path)?,
        None => io::read_to_string(io::stdin())?,
    };
    let model = LanguageModel::open(&find_model_path()?)?;
    let settings = Settings::read(&find_settings_path()?)?;
    let tokens = tokenize(&text);

    let corrected = Corrector::new(&model, &settings).correct(&tokens)?;

    let mut output = io::stdout();
    output.write_all(corrected.concat().as_bytes())?;
    // The output keeps a last line without line break until then, and the changes
    // would come before it.
    output.flush()?;
    if lists_changes {
        print_changes(&tokens, &corrected);
    }
    Ok(())
}

fn print_changes(tokens: &[Token], corrected: &[String]) {
    // Separates the changes from the corrected text, whose last line may lack its
    // line break.
    eprintln!();
    for (token, corrected) in tokens.iter().zip(corrected) {
        if token.text != corrected {
            eprintln!("{} → {corrected}", token.text);
        }
    }
}

fn evaluate(files: &[PathBuf]) -> Result<()> {
    let texts = files
        .iter()
        .map(|path| read_text(path))
        .collect::<Result<Vec<_>>>()?;
    let model = LanguageModel::open(&find_model_path()?)?;
    let settings = Settings::read(&find_settings_path()?)?;

    print_evaluation(&evaluation::evaluate(
        &Corrector::new(&model, &settings),
        &texts,
    )?);
    Ok(())
}

fn print_evaluation(evaluation: &Evaluation) {
    let errors = evaluation.count_errors();
    println!(
        "{} words, {} of them simplified",
        evaluation.words, evaluation.simplified
    );
    if evaluation.words > 0 {
        let share = 100.0 * errors as f64 / evaluation.words as f64;
        println!("{errors} wrong after correction ({share:.2} %)");
    }
    let mut sorted: Vec<_> = evaluation.errors.iter().collect();
    sorted.sort_by_key(|(reading, count)| (Reverse(**count), *reading));
    for (reading, count) in sorted.into_iter().take(SHOWN_ERRORS) {
        println!("{count:5}  {} → {}", reading.expected, reading.actual);
    }
}

fn read_text(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))
}

fn find_model_path() -> Result<PathBuf> {
    let data = dirs::data_dir().context("no data directory for this user")?;
    Ok(data.join("ortograf/model.sqlite"))
}

fn find_settings_path() -> Result<PathBuf> {
    let configuration = dirs::config_dir().context("no configuration directory for this user")?;
    Ok(configuration.join("ortograf/config.toml"))
}
