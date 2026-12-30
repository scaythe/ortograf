//! Tests the steps of the correction together.

use ortograf::choice::choose_readings;
use ortograf::model::{Lexicon, LexiconWord, ModelSources, build_model};
use ortograf::readings::find_readings;
use ortograf::settings::Settings;
use ortograf::tokens::{TokenKind, tokenize};
use rusqlite::Connection;

const SENTENCES: [&str; 11] = [
    "Il va à la mer.",
    "Il a la clé.",
    "Où est l'homme qui a mangé ?",
    "Pierre ou Marie mange.",
    "Il est marié.",
    "Un chat dans l'appartement.",
    "La salle est grande.",
    "Une assiette sale.",
    "L'ami a des amis.",
    "Il prépare la salle.",
    "Il a préparé la salle.",
];
const SETTINGS: &str = r#"
    words = ["git", "Zoé", "ij"]
    [abbreviations]
    ds = "dans"
    ajd = "aujourd'hui"
    ide = "IntelliJ"
    am = ["ami", "amis"]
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
fn correct_replaces_a_known_word_only_when_the_context_calls_for_it() {
    assert_eq!(correct("la sale est grande"), "la salle est grande");
    assert_eq!(correct("une assiette sale"), "une assiette sale");
    assert_eq!(correct("sale"), "sale");
}

#[test]
fn correct_keeps_a_known_word_typed_with_more_than_its_simplified_form() {
    assert_eq!(correct("salle"), "salle");
    assert_eq!(correct("où"), "où");
}

#[test]
fn correct_adds_the_diacritics_that_a_known_word_lacks_when_the_context_calls_for_it() {
    assert_eq!(correct("il a prépare la salle"), "il a préparé la salle");
    assert_eq!(correct("il prépare la salle"), "il prépare la salle");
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
fn correct_keeps_the_text_between_double_quotation_marks() {
    assert_eq!(
        correct("il va a la mer \"il a la cle\""),
        "il va à la mer \"il a la cle\""
    );
    assert_eq!(correct("« il a la cle »"), "« il a la clé »");
    assert_eq!(correct("\"il a la cle"), "\"il a la clé");
}

#[test]
fn correct_applies_the_settings() {
    assert_eq!(correct("git"), "git");
    assert_eq!(correct("zoe"), "Zoé");
    assert_eq!(correct("dij"), "d'ij");
    assert_eq!(correct("qij"), "qu'ij");
    assert_eq!(correct("dgit"), "dgit");
    assert_eq!(correct("lide"), "l'IntelliJ");
    assert_eq!(
        correct("Ds l'apartement ajd"),
        "Dans l'appartement aujourd'hui"
    );
}

#[test]
fn correct_chooses_the_text_of_an_abbreviation_from_the_context() {
    assert_eq!(correct("il a des am"), "il a des amis");
    assert_eq!(correct("lam"), "l'ami");
}

#[test]
fn correct_accepts_an_empty_text() {
    assert_eq!(correct(""), "");
}

fn correct(text: &str) -> String {
    let sources = ModelSources {
        // The model relies little on a sequence of words met only once.
        sentences: SENTENCES.repeat(5).into_iter().map(str::to_owned).collect(),
        lexicon: list_words(&SENTENCES),
        ..ModelSources::default()
    };
    let model = build_model(Connection::open_in_memory().unwrap(), &sources).unwrap();
    let settings = Settings::parse(SETTINGS).unwrap();
    let readings = find_readings(
        &tokenize(text),
        &model.dictionary(),
        &model.pronouncer(),
        &settings,
    )
    .unwrap();
    let corrected = choose_readings(&readings, &model.statistics()).unwrap();
    corrected.into_iter().map(|token| token.text).collect()
}

fn list_words(sentences: &[&str]) -> Lexicon {
    sentences
        .iter()
        .flat_map(|sentence| tokenize(sentence))
        .filter(|token| token.kind == TokenKind::Word)
        .map(|token| token.text.to_lowercase())
        // "git", a word of the settings, has the same simplified spelling.
        .chain(["gît"].map(str::to_owned))
        .map(|word| (word, build_word()))
        .collect()
}

fn build_word() -> LexiconWord {
    LexiconWord {
        frequency: 1.0,
        ..LexiconWord::default()
    }
}
