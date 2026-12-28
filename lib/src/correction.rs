//! Corrects a text, by the steps from its tokens to its capitals.

use anyhow::Result;

use crate::capitals::capitalize_sentences;
use crate::choice::choose_readings;
use crate::model::Model;
use crate::readings::{TokenReadings, find_readings};
use crate::settings::Settings;
use crate::tokens::{CorrectedToken, tokenize};

pub struct Correction<'a> {
    pub readings: Vec<TokenReadings<'a>>,
    pub tokens: Vec<CorrectedToken<'a>>,
}

pub fn correct_text<'a>(
    text: &'a str,
    model: &Model,
    settings: &Settings,
) -> Result<Correction<'a>> {
    let readings = find_readings(
        &tokenize(text),
        &model.dictionary(),
        &model.pronouncer(),
        settings,
    )?;
    let chosen = choose_readings(&readings, &model.statistics())?;
    let tokens = capitalize_sentences(&chosen);
    Ok(Correction { readings, tokens })
}
