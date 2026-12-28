mod capitals;
mod correction;
mod evaluation;
mod model;
mod output;
mod readings;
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

use capitals::capitalize_sentences;
use correction::{Corrector, Doubt};
use evaluation::WrongReadings;
use model::{LanguageModel, build_model};
use output::{Format, write_text};
use settings::Settings;
use tokens::{Token, tokenize};

const SHOWN_ERRORS: usize = 20;
/// Number of tokens shown on each side of a doubtful one.
const SHOWN_CONTEXT: usize = 6;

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
        } => correct(file.as_deref(), format, changes),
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

fn correct(file: Option<&Path>, format: Format, lists_changes: bool) -> Result<()> {
    let text = match file {
        Some(path) => read_text(path)?,
        None => io::read_to_string(io::stdin())?,
    };
    let model = LanguageModel::open(&find_model_path()?)?;
    let settings = Settings::read(&find_settings_path()?)?;
    let tokens = tokenize(&text);

    let corrector = Corrector::new(&model, &settings);
    let corrected = capitalize_sentences(&tokens, &corrector.correct(&tokens)?);

    let mut output = io::stdout();
    output.write_all(write_text(&tokens, &corrected, format).as_bytes())?;
    // The output keeps a last line without line break until then, and the changes
    // would come before it.
    output.flush()?;
    if lists_changes {
        print_changes(&tokens, &corrected);
        print_doubts(&corrected, &corrector.find_doubts(&tokens)?);
    }
    Ok(())
}

fn print_changes(tokens: &[Token], corrected: &[String]) {
    // Separates the changes from the corrected text, whose last line may lack its
    // line break.
    eprintln!();
    let texts: Vec<_> = tokens
        .iter()
        .zip(corrected)
        .map(|(token, corrected)| (token.text, corrected.as_str()))
        .collect();
    // A space that becomes a hyphen joins two words, so it does not separate them.
    let is_kept_space =
        |(typed, corrected): &(&str, &str)| typed == corrected && typed.trim().is_empty();
    for words in texts.split(is_kept_space) {
        let (typed, corrected): (String, String) = words.iter().copied().unzip();
        if typed != corrected {
            eprintln!("{typed} → {corrected}");
        }
    }
}

fn print_doubts(corrected: &[String], doubts: &[Doubt]) {
    for doubt in doubts {
        print_doubt(corrected, doubt);
    }
}

fn print_doubt(
    corrected: &[String],
    Doubt {
        index,
        alternatives,
    }: &Doubt,
) {
    let before = corrected[index.saturating_sub(SHOWN_CONTEXT)..*index].concat();
    let after = corrected[index + 1..corrected.len().min(index + 1 + SHOWN_CONTEXT)].concat();
    let context = format!("{before}[{}]{after}", corrected[*index]).replace('\n', " ");
    // The quotes show a space, which can be the alternative of a hyphen.
    let alternatives: Vec<_> = alternatives
        .iter()
        .map(|text| format!("\"{text}\""))
        .collect();
    eprintln!("? {} : {}", alternatives.join(", "), context.trim());
}

fn evaluate(files: &[PathBuf]) -> Result<()> {
    let texts = files
        .iter()
        .map(|path| read_text(path))
        .collect::<Result<Vec<_>>>()?;
    let model = LanguageModel::open(&find_model_path()?)?;
    let settings = Settings::read(&find_settings_path()?)?;

    let evaluation = evaluation::evaluate(&Corrector::new(&model, &settings), &texts)?;

    println!("{} words", evaluation.words);
    println!("Wrong after the correction of the simplified texts:");
    print_errors(&evaluation.errors, evaluation.words);
    println!("Wrong after the correction of the original texts:");
    print_errors(&evaluation.added_errors, evaluation.words);
    Ok(())
}

fn print_errors(errors: &WrongReadings, words: usize) {
    let count: usize = errors.values().sum();
    let share = 100.0 * count as f64 / words.max(1) as f64;
    println!("{count:5}  {share:.2} %");
    let mut sorted: Vec<_> = errors.iter().collect();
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
