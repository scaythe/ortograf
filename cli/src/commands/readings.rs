//! Lists the possible readings of a text, as lines of JSON.

use std::path::Path;

use anyhow::Result;
use ortograf::readings::{TokenReadings, find_readings};
use ortograf::tokens::{TokenKind, tokenize};
use ortograf::user_files::{open_model, read_settings};
use serde::Serialize;

use crate::files::{read_input, write_output};

/// A line of the output.
#[derive(Serialize)]
struct Line<'a> {
    text: &'a str,
    kind: &'static str,
    readings: Vec<&'a str>,
}

/// Writes a JSON object by line for each token of a text, spaces included.
pub fn list_readings(file: Option<&Path>) -> Result<()> {
    let text = read_input(file)?;
    let model = open_model()?;
    let settings = read_settings()?;
    let readings = find_readings(
        &tokenize(&text),
        &model.dictionary(),
        &model.pronouncer(),
        &settings,
    )?;
    write_output(&write_lines(&readings)?)
}

fn write_lines(readings: &[TokenReadings]) -> Result<String> {
    let mut lines = String::new();
    for token_readings in readings {
        lines.push_str(&serde_json::to_string(&describe_token(token_readings))?);
        lines.push('\n');
    }
    Ok(lines)
}

fn describe_token<'a>(token_readings: &'a TokenReadings) -> Line<'a> {
    Line {
        text: token_readings.token.text,
        kind: name_kind(token_readings.token.kind),
        readings: token_readings
            .readings
            .iter()
            .map(|reading| reading.text.as_str())
            .collect(),
    }
}

fn name_kind(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::Word => "word",
        TokenKind::Verbatim => "verbatim",
        TokenKind::Italic => "italic",
        TokenKind::Code => "code",
        TokenKind::Quote => "quote",
        TokenKind::Mark => "mark",
        TokenKind::Space => "space",
    }
}
