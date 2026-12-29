//! Corrects a text.

use std::path::Path;

use anyhow::Result;
use ortograf::choice::{Choice, Doubt, find_doubts};
use ortograf::correction::correct_text;
use ortograf::output::{Format, write_text};
use ortograf::tokens::CorrectedToken;
use ortograf::user_files::{open_model, read_settings};

use crate::files::{read_input, write_output};

/// Number of tokens shown on each side of a doubtful one.
const SHOWN_CONTEXT: usize = 6;

pub fn correct(file: Option<&Path>, format: Format) -> Result<()> {
    let text = read_input(file)?;
    let correction = correct_text(&text, &open_model()?, &read_settings()?)?;
    write_output(&write_text(&correction.tokens, format))
}

/// Corrects a text, then lists the changed words and the doubtful ones on the
/// standard error.
pub fn correct_with_changes(file: Option<&Path>, format: Format) -> Result<()> {
    let text = read_input(file)?;
    let model = open_model()?;
    let correction = correct_text(&text, &model, &read_settings()?)?;
    let doubts = find_doubts(&correction.readings, &model.statistics())?;

    write_output(&write_text(&correction.tokens, format))?;
    // Separates the changes from the text, whose last line may lack its line
    // break.
    eprintln!();
    print_changes(&correction.tokens);
    print_doubts(&correction.tokens, &doubts);
    Ok(())
}

fn print_changes(tokens: &[CorrectedToken]) {
    for words in tokens.split(is_kept_space) {
        let typed: String = words.iter().map(|word| word.token.text).collect();
        let corrected = join_texts(words);
        if typed != corrected {
            eprintln!("{typed} → {corrected}{}", describe_deviations(words));
        }
    }
}

/// Writes the names of the deviations of some words between parentheses, if any.
fn describe_deviations(words: &[CorrectedToken]) -> String {
    let mut names: Vec<_> = words
        .iter()
        .filter_map(|word| Some(word.deviation?.name()))
        .collect();
    names.dedup();
    if names.is_empty() {
        return String::new();
    }
    format!(" ({})", names.join(", "))
}

/// Leaves out a space that becomes a hyphen, because it joins two words.
fn is_kept_space(corrected: &CorrectedToken) -> bool {
    corrected.token.is_space() && corrected.token.text == corrected.text
}

fn print_doubts(corrected: &[CorrectedToken], doubts: &[Doubt]) {
    for doubt in doubts {
        eprintln!("? {}", write_context(corrected, doubt.index));
        for choice in &doubt.choices {
            eprintln!("{}", describe_choice(choice));
        }
    }
}

fn describe_choice(choice: &Choice) -> String {
    let percentage = 100.0 * choice.probability;
    let text = quote_space(&choice.text);
    let mark = if choice.is_typed { " (typed)" } else { "" };
    format!("{percentage:6.0} %  {text}{mark}")
}

/// Writes a space between quotes, which show it. It can be the alternative of a
/// hyphen.
fn quote_space(text: &str) -> String {
    if text.trim().is_empty() {
        return format!("\"{text}\"");
    }
    text.to_owned()
}

/// Writes a token between brackets, with the text around it.
fn write_context(corrected: &[CorrectedToken], index: usize) -> String {
    let start = index.saturating_sub(SHOWN_CONTEXT);
    let end = corrected.len().min(index + 1 + SHOWN_CONTEXT);
    let before = join_texts(&corrected[start..index]);
    let after = join_texts(&corrected[index + 1..end]);
    let context = format!("{before}[{}]{after}", corrected[index].text);
    context.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn join_texts(corrected: &[CorrectedToken]) -> String {
    corrected.iter().map(|token| token.text.as_str()).collect()
}
