//! Tests the steps of the correction together.

use ortograf::choice::choose_readings;
use ortograf::model::{Lexicon, build_model};
use ortograf::readings::find_readings;
use ortograf::settings::Settings;
use ortograf::tokens::{TokenKind, tokenize};
use rusqlite::Connection;

const SENTENCES: [&str; 6] = [
    "Il va à la mer.",
    "Il a la clé.",
    "Où est l'homme qui a mangé ?",
    "Pierre ou Marie mange.",
    "Il est marié.",
    "Un chat dans l'appartement.",
];
const SETTINGS: &str = r#"
    words = ["git", "Zoé"]
    [abbreviations]
    ds = "dans"
    ajd = "aujourd'hui"
"#;

#[test]
fn correct_chooses_the_reading_from_the_context() {
    assert_eq!(correct("il va a la mer"), "il va à la mer");
    assert_eq!(correct("il a la cle"), "il a la clé");
}

#[test]
fn correct_restores_the_letters_that_a_word_lacks() {
    assert_eq!(correct("l'ome qi a mange"), "l'homme qui a mangé");
}

#[test]
fn correct_keeps_a_known_word_typed_with_more_than_its_simplified_form() {
    assert_eq!(correct("salle"), "salle");
    assert_eq!(correct("où"), "où");
}

#[test]
fn correct_keeps_capitals_apostrophes_and_spaces() {
    assert_eq!(correct("Ou  est\nl’ome ?"), "Où  est\nl’homme ?");
}

#[test]
fn correct_keeps_a_known_name_inside_a_sentence() {
    assert_eq!(correct("Pierre ou Marie"), "Pierre ou Marie");
}

#[test]
fn correct_keeps_unknown_words_and_code() {
    let text = "xyzzy ù `il va a la mer` src/cle.rs";

    assert_eq!(correct(text), text);
}

#[test]
fn correct_applies_the_settings() {
    assert_eq!(correct("git"), "git");
    assert_eq!(correct("zoe"), "Zoé");
    assert_eq!(
        correct("Ds l'apartement ajd"),
        "Dans l'appartement aujourd'hui"
    );
}

#[test]
fn correct_accepts_an_empty_text() {
    assert_eq!(correct(""), "");
}

fn correct(text: &str) -> String {
    let sentences = SENTENCES.map(str::to_owned);
    let connection = Connection::open_in_memory().unwrap();
    let model = build_model(connection, &sentences, &list_words(&sentences)).unwrap();
    let settings = Settings::parse(SETTINGS).unwrap();
    let readings = find_readings(&tokenize(text), &model.dictionary(), &settings).unwrap();
    let corrected = choose_readings(&readings, &model.statistics()).unwrap();
    corrected.into_iter().map(|token| token.text).collect()
}

fn list_words(sentences: &[String]) -> Lexicon {
    sentences
        .iter()
        .flat_map(|sentence| tokenize(sentence))
        .filter(|token| token.kind == TokenKind::Word)
        .map(|token| token.text.to_lowercase())
        .chain(["gît", "sale", "salle"].map(str::to_owned))
        .map(|word| (word, 1.0))
        .collect()
}
