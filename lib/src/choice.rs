//! Chooses the most probable readings of a text, from the statistics.

use std::slice;

use anyhow::Result;

use crate::readings::{Part, Reading, TokenReadings};
use crate::sequences::{ReadingEntries, Sequence, SequenceFinder};
use crate::statistics::{Entry, Statistics};
use crate::tokens::CorrectedToken;

/// A token is doubtful when another text is less than this many times less
/// probable than the most probable one.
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

/// A token for which several texts are almost as probable.
#[derive(Debug, PartialEq)]
pub struct Doubt {
    /// The position of the token in the text.
    pub index: usize,
    /// The most probable comes first.
    pub choices: Vec<Choice>,
}

#[derive(Debug, PartialEq)]
pub struct Choice {
    pub text: String,
    /// The probability of this text among all those that the token can stand
    /// for. A typed word that exists has an advantage in it.
    pub probability: f64,
    pub is_typed: bool,
}

pub fn find_doubts(text: &[TokenReadings], statistics: &Statistics) -> Result<Vec<Doubt>> {
    let mut choices_by_token = Vec::with_capacity(text.len());
    for sentence in split_sentences(text) {
        choices_by_token.extend(find_probable_choices(sentence, statistics)?);
    }
    let doubts = choices_by_token
        .into_iter()
        .enumerate()
        .filter(|(_, choices)| choices.len() > 1)
        .map(|(index, choices)| Doubt { index, choices });
    Ok(doubts.collect())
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
        origin: reading.origin,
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
        .map(|(token_readings, choice)| {
            let reading = &token_readings.readings[*choice];
            CorrectedToken {
                token: token_readings.token,
                text: reading.text.clone(),
                deviation: reading.deviation,
            }
        })
        .collect()
}

/// Returns, for each token of a sentence, the texts that are almost as probable
/// as the best one, which is among them.
fn find_probable_choices(
    sentence: &[TokenReadings],
    statistics: &Statistics,
) -> Result<Vec<Vec<Choice>>> {
    let entries = find_entries(sentence, statistics)?;
    let finder = SequenceFinder::new(statistics);
    let find = |(index, token_readings): (usize, &TokenReadings)| {
        let scores = entries[index]
            .iter()
            .map(|reading| score_with(&finder, &entries, index, reading))
            .collect::<Result<Vec<_>>>()?;
        let mut choices = list_choices(token_readings, &compute_probabilities(&scores));
        choices.sort_by(|a, b| b.probability.total_cmp(&a.probability));
        let min_probability = choices[0].probability / MAX_DOUBT_RATIO;
        choices.retain(|choice| choice.probability > min_probability);
        Ok(choices)
    };
    sentence.iter().enumerate().map(find).collect()
}

/// Turns scores, which are logarithms, into probabilities whose sum is 1.
fn compute_probabilities(scores: &[f64]) -> Vec<f64> {
    let best = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let relative: Vec<f64> = scores.iter().map(|score| (score - best).exp()).collect();
    let total: f64 = relative.iter().sum();
    relative.iter().map(|value| value / total).collect()
}

/// Lists the texts of the readings of a token. Readings with the same text, such
/// as a word and the same letters after an elided one, are one choice.
fn list_choices(token_readings: &TokenReadings, probabilities: &[f64]) -> Vec<Choice> {
    let mut choices: Vec<Choice> = Vec::new();
    for (reading, probability) in token_readings.readings.iter().zip(probabilities) {
        match choices
            .iter_mut()
            .find(|choice| choice.text == reading.text)
        {
            Some(choice) => choice.probability += probability,
            None => choices.push(Choice {
                text: reading.text.clone(),
                probability: *probability,
                is_typed: reading.text == token_readings.token.text,
            }),
        }
    }
    choices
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

fn borrow_all(entries: &[Vec<ReadingEntries>]) -> Vec<&[ReadingEntries]> {
    entries.iter().map(Vec::as_slice).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::build;
    use crate::readings::find_readings;
    use crate::settings::Settings;
    use crate::tokens::tokenize;

    #[test]
    fn compute_probabilities_keeps_the_ratios_of_the_scores() {
        let actual = compute_probabilities(&[-1000.0, -1000.0 + 3_f64.ln()]);

        let expected = [0.25, 0.75];
        for (actual, expected) in actual.iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-9, "{actual} {expected}");
        }
    }

    #[test]
    fn list_choices_adds_the_probabilities_of_the_same_text() {
        let model = build(&["Oui."], &[("l'une", 1.0), ("une", 1.0)]);
        let readings = find_readings(
            &tokenize("lune"),
            &model.dictionary(),
            &model.pronouncer(),
            &Settings::default(),
        )
        .unwrap();
        let texts: Vec<_> = readings[0].readings.iter().map(|r| &r.text[..]).collect();
        assert_eq!(texts, ["l'une", "l'une", "lune"]);

        let actual = list_choices(&readings[0], &[0.25, 0.25, 0.5]);

        let expected = [("l'une", false), ("lune", true)].map(|(text, is_typed)| Choice {
            text: text.to_owned(),
            probability: 0.5,
            is_typed,
        });
        assert_eq!(actual, expected);
    }

    #[test]
    fn choose_readings_does_not_need_a_punctuation_mark_at_the_end() {
        let mut sentences = vec!["Elle a passé."; 300];
        sentences.push("Elle a passé");
        let words = ["elle", "a", "passé", "passe"].map(|word| (word, 1.0));
        let model = build(&sentences, &words);

        for (text, expected) in [
            ("elle a passe.", "elle a passé."),
            ("elle a passe", "elle a passé"),
        ] {
            let readings = find_readings(
                &tokenize(text),
                &model.dictionary(),
                &model.pronouncer(),
                &Settings::default(),
            )
            .unwrap();
            let chosen = choose_readings(&readings, &model.statistics()).unwrap();
            let actual: String = chosen.into_iter().map(|token| token.text).collect();

            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn find_doubts_lists_the_texts_from_the_most_probable() {
        let model = build(&["Oui."], &[("passe", 1.0), ("passé", 30.0), ("où", 1.0)]);
        let readings = find_readings(
            &tokenize("où passe"),
            &model.dictionary(),
            &model.pronouncer(),
            &Settings::default(),
        )
        .unwrap();

        let actual = find_doubts(&readings, &model.statistics()).unwrap();

        let [doubt] = &actual[..] else {
            panic!("expected one doubt: {actual:?}");
        };
        let texts: Vec<_> = doubt
            .choices
            .iter()
            .map(|c| (&c.text[..], c.is_typed))
            .collect();
        assert_eq!(doubt.index, 2);
        assert_eq!(texts, [("passe", true), ("passé", false)]);
        assert!(doubt.choices[0].probability > doubt.choices[1].probability);
    }
}
