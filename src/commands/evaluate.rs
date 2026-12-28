//! Measures how well the correction restores texts.

use std::cmp::Reverse;
use std::path::PathBuf;

use anyhow::Result;
use ortograf::choice::choose_readings;
use ortograf::evaluation::{self, Evaluation, WrongReadings};
use ortograf::model::Model;
use ortograf::readings::find_readings;
use ortograf::settings::Settings;
use ortograf::tokens::Token;

use crate::files::{open_model, read_input, read_settings, read_text};

const SHOWN_ERRORS: usize = 20;

pub fn evaluate(files: &[PathBuf]) -> Result<()> {
    let texts = read_texts(files)?;
    let model = open_model()?;
    let settings = read_settings()?;
    let correct = |tokens: &[Token]| correct_tokens(tokens, &model, &settings);
    print_evaluation(&evaluation::evaluate(&texts, correct)?);
    Ok(())
}

/// Reads the files, or the standard input without any.
fn read_texts(files: &[PathBuf]) -> Result<Vec<String>> {
    if files.is_empty() {
        return Ok(vec![read_input(None)?]);
    }
    files.iter().map(|path| read_text(path)).collect()
}

fn correct_tokens(tokens: &[Token], model: &Model, settings: &Settings) -> Result<Vec<String>> {
    let readings = find_readings(tokens, &model.dictionary(), settings)?;
    let corrected = choose_readings(&readings, &model.statistics())?;
    Ok(corrected.into_iter().map(|token| token.text).collect())
}

fn print_evaluation(evaluation: &Evaluation) {
    println!("{} words", evaluation.words);
    println!("Wrong after the correction of the simplified texts:");
    print_errors(&evaluation.errors, evaluation.words);
    println!("Wrong after the correction of the original texts:");
    print_errors(&evaluation.added_errors, evaluation.words);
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
