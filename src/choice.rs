//! Chooses the most probable readings of a text, from the statistics.

use std::slice;

use anyhow::Result;

use crate::readings::{Part, Reading, TokenReadings};
use crate::sequences::{ReadingEntries, Sequence, SequenceFinder};
use crate::statistics::{Entry, Statistics};
use crate::tokens::CorrectedToken;

/// A choice is doubtful when another reading is less than this many times less
/// probable.
const MAX_DOUBT_RATIO: f64 = 30.0;

/// Gives to each token the text of its most probable reading.
pub fn choose_readings<'a>(
    text: &[TokenReadings<'a>],
    statistics: &Statistics,
) -> Result<Vec<CorrectedToken<'a>>> {
    let mut corrected = Vec::with_capacity(text.len());
    for sentence in split_sentences(text) {
        let entries = find_entries(sentence, statistics)?;
        let best = SequenceFinder::new(statistics).find_best(&borrow_all(&entries))?;
        corrected.extend(write_choices(sentence, &best));
    }
    Ok(corrected)
}

/// Returns, for each token, the texts that are almost as probable as the chosen
/// one.
pub fn find_alternatives(
    text: &[TokenReadings],
    statistics: &Statistics,
) -> Result<Vec<Vec<String>>> {
    let mut alternatives = Vec::with_capacity(text.len());
    for sentence in split_sentences(text) {
        alternatives.extend(find_sentence_alternatives(sentence, statistics)?);
    }
    Ok(alternatives)
}

fn split_sentences<'t, 'a>(
    text: &'t [TokenReadings<'a>],
) -> impl Iterator<Item = &'t [TokenReadings<'a>]> {
    text.split_inclusive(|token_readings| token_readings.token.ends_sentence())
}

fn find_entries(
    sentence: &[TokenReadings],
    statistics: &Statistics,
) -> Result<Vec<Vec<ReadingEntries>>> {
    let find = |reading: &Reading| find_reading_entries(reading, statistics);
    sentence
        .iter()
        .map(|token_readings| token_readings.readings.iter().map(find).collect())
        .collect()
}

fn find_reading_entries(reading: &Reading, statistics: &Statistics) -> Result<ReadingEntries> {
    let find = |part: &Part| find_part_entry(part, statistics);
    Ok(ReadingEntries {
        entries: reading.parts.iter().map(find).collect::<Result<_>>()?,
        is_typed: reading.is_typed,
    })
}

fn find_part_entry(part: &Part, statistics: &Statistics) -> Result<Option<Entry>> {
    match part {
        Part::Text(text) => statistics.find_entry(text),
        Part::Verbatim => statistics.find_verbatim().map(Some),
    }
}

fn write_choices<'a>(sentence: &[TokenReadings<'a>], best: &Sequence) -> Vec<CorrectedToken<'a>> {
    sentence
        .iter()
        .zip(&best.choices)
        .map(|(token_readings, choice)| CorrectedToken {
            token: token_readings.token,
            text: token_readings.readings[*choice].text.clone(),
        })
        .collect()
}

fn find_sentence_alternatives(
    sentence: &[TokenReadings],
    statistics: &Statistics,
) -> Result<Vec<Vec<String>>> {
    let entries = find_entries(sentence, statistics)?;
    let finder = SequenceFinder::new(statistics);
    let best = finder.find_best(&borrow_all(&entries))?;
    let find = |(index, token_readings): (usize, &TokenReadings)| {
        let probable = find_probable_choices(&finder, &entries, &best, index)?;
        Ok(list_other_texts(
            &token_readings.readings,
            best.choices[index],
            &probable,
        ))
    };
    sentence.iter().enumerate().map(find).collect()
}

/// Returns the choices for a token that give a sentence almost as probable as
/// the best one.
fn find_probable_choices(
    finder: &SequenceFinder,
    entries: &[Vec<ReadingEntries>],
    best: &Sequence,
    index: usize,
) -> Result<Vec<usize>> {
    let mut probable = Vec::new();
    for (choice, reading) in entries[index].iter().enumerate() {
        let score = score_with(finder, entries, index, reading)?;
        if best.score - score < MAX_DOUBT_RATIO.ln() {
            probable.push(choice);
        }
    }
    Ok(probable)
}

/// Returns the score of the best sequence that holds this reading.
fn score_with(
    finder: &SequenceFinder,
    entries: &[Vec<ReadingEntries>],
    index: usize,
    reading: &ReadingEntries,
) -> Result<f64> {
    let mut imposed = borrow_all(entries);
    imposed[index] = slice::from_ref(reading);
    Ok(finder.find_best(&imposed)?.score)
}

fn list_other_texts(readings: &[Reading], chosen: usize, choices: &[usize]) -> Vec<String> {
    choices
        .iter()
        .map(|choice| &readings[*choice].text)
        .filter(|text| **text != readings[chosen].text)
        .cloned()
        .collect()
}

fn borrow_all(entries: &[Vec<ReadingEntries>]) -> Vec<&[ReadingEntries]> {
    entries.iter().map(Vec::as_slice).collect()
}
