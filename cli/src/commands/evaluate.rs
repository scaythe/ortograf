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
use ortograf::user_files::{open_model, read_settings};

use crate::files::{read_input, read_text, write_output};

const SHOWN_ERRORS: usize = 20;

pub fn evaluate(files: &[PathBuf]) -> Result<()> {
    let texts = read_texts(files)?;
    let model = open_model()?;
    let settings = read_settings()?;
    let correct = |tokens: &[Token]| correct_tokens(tokens, &model, &settings);
    write_output(&describe_evaluation(&evaluation::evaluate(
        &texts, correct,
    )?))
}

/// Reads the files, or the standard input without any.
fn read_texts(files: &[PathBuf]) -> Result<Vec<String>> {
    if files.is_empty() {
        return Ok(vec![read_input(None)?]);
    }
    files.iter().map(|path| read_text(path)).collect()
}

fn correct_tokens(tokens: &[Token], model: &Model, settings: &Settings) -> Result<Vec<String>> {
    let readings = find_readings(tokens, &model.dictionary(), &model.pronouncer(), settings)?;
    let corrected = choose_readings(&readings, &model.statistics())?;
    Ok(corrected.into_iter().map(|token| token.text).collect())
}

fn describe_evaluation(evaluation: &Evaluation) -> String {
    format!(
        "{} words\nWrong after the correction of the simplified texts:\n{}\
         Wrong after the correction of the original texts:\n{}\
         {} distinct words\nWrong after the correction of each word alone:\n{}",
        evaluation.words,
        describe_errors(&evaluation.errors, evaluation.words),
        describe_errors(&evaluation.added_errors, evaluation.words),
        evaluation.distinct_words,
        describe_errors(&evaluation.isolated_errors, evaluation.distinct_words),
    )
}

fn describe_errors(errors: &WrongReadings, words: usize) -> String {
    let count: usize = errors.values().sum();
    let share = 100.0 * count as f64 / words.max(1) as f64;
    let mut sorted: Vec<_> = errors.iter().collect();
    sorted.sort_by_key(|(reading, count)| (Reverse(**count), *reading));
    let shown: String = sorted
        .into_iter()
        .take(SHOWN_ERRORS)
        .map(|(reading, count)| format!("{count:5}  {} → {}\n", reading.expected, reading.actual))
        .collect();
    format!("{count:5}  {share:.2} %\n{shown}")
}
