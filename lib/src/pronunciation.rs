//! Finds the words that sound like a typed one, such as "orchestre" for
//! "orkestre".

use std::collections::BTreeMap;

use anyhow::Result;

use crate::dictionary::Dictionary;
use crate::elision::{ELIDED_WORDS, elide_before, strip_elided};
use crate::graphemes::simplify_phoneme;
use crate::pronouncer::Pronouncer;
use crate::simplify::SimplifiedForm;
use crate::words::normalize_word;

/// The sounds that can follow themselves in a word, because each stands for two
/// close ones: "fille" ends with an i and a y sound, both written "i".
const REPEATABLE_SOUNDS: &str = "iuE";

/// The sounds of a word. Close ones, such as those of "é" and "è", are the same.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pronunciation(String);

impl Pronunciation {
    /// Reads the notation of Lexique, or the sounds of some graphemes.
    pub fn from_lexique(phonemes: &str) -> Self {
        let mut sounds = String::new();
        for sound in phonemes.chars().filter_map(simplify_phoneme) {
            if !sounds.ends_with(sound) || REPEATABLE_SOUNDS.contains(sound) {
                sounds.push(sound);
            }
        }
        // "isme" is pronounced with an s or with a z.
        Self(sounds.replace("zm", "sm"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A text that sounds like a typed word.
#[derive(Debug, PartialEq)]
pub struct SimilarText {
    pub text: String,
    /// The probability that the typed word is pronounced so.
    pub probability: f64,
}

/// Returns the words of the dictionary that sound like this one, alone or after
/// an elided word. A word is left out when the typed one has the same simplified
/// spelling, or only adds letters to its end, as "validations" does to
/// "validation".
pub fn find_by_pronunciation(
    word: &str,
    dictionary: &Dictionary,
    pronouncer: &Pronouncer,
) -> Result<Vec<SimilarText>> {
    let word = word.to_lowercase();
    let mut texts = find_words(&word, dictionary, pronouncer)?;
    for elided in ELIDED_WORDS {
        let Some(rest) = strip_elided(&word, elided) else {
            continue;
        };
        let words = find_words(rest, dictionary, pronouncer)?;
        texts.extend(words.iter().filter_map(|similar| similar.elide(elided)));
    }
    Ok(texts)
}

fn find_words(
    word: &str,
    dictionary: &Dictionary,
    pronouncer: &Pronouncer,
) -> Result<Vec<SimilarText>> {
    let mut probabilities: BTreeMap<String, f64> = BTreeMap::new();
    for guess in pronouncer.guess(word)? {
        for found in dictionary.find_by_pronunciation(&guess.pronunciation)? {
            *probabilities.entry(found).or_default() += guess.probability;
        }
    }
    probabilities.retain(|candidate, _| !has_more_letters(word, candidate));
    let texts = probabilities.into_iter();
    Ok(texts
        .map(|(text, probability)| SimilarText { text, probability })
        .collect())
}

impl SimilarText {
    /// Adds an elided word before this one, if it allows it.
    fn elide(&self, elided: &str) -> Option<Self> {
        Some(Self {
            text: elide_before(elided, &self.text)?,
            probability: self.probability,
        })
    }
}

/// Tells whether the simplified spelling of a word starts with that of another
/// one. Typing a word in a simpler way never adds letters to it, so the first
/// word does not stand for the other one.
fn has_more_letters(word: &str, other: &str) -> bool {
    let form = SimplifiedForm::of(word);
    form.as_str()
        .starts_with(SimplifiedForm::of(other).as_str())
}

/// Tells whether a typed word lacks the end of a text that sounds like it. This
/// end is silent when another similar text does without it: "bato" lacks the "x"
/// of "bateaux", as "bateau" shows.
pub fn omits_silent_ending(typed: &str, text: &str, similar_texts: &[SimilarText]) -> bool {
    let typed = normalize_word(typed);
    let is_omitted = |ending: &str| !ending.is_empty() && !typed.ends_with(ending);
    similar_texts
        .iter()
        .filter_map(|similar| text.strip_prefix(&similar.text))
        .any(is_omitted)
}

#[cfg(test)]
pub mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::graphemes::{Grapheme, MIN_GRAPHEME_COUNT, split_graphemes};
    use crate::model::{LexiconWord, Model, ModelSources, build_model};
    use crate::verb_forms::{Mood, VerbForm};

    #[test]
    fn omits_silent_ending_compares_the_similar_texts() {
        let similar_texts = ["bateau", "bateaux"].map(|text| SimilarText {
            text: text.to_owned(),
            probability: 1.0,
        });
        for (typed, text, expected) in [
            ("bato", "bateau", false),
            ("bato", "bateaux", true),
            ("Batox", "bateaux", false),
        ] {
            let actual = omits_silent_ending(typed, text, &similar_texts);

            assert_eq!(actual, expected, "{typed} {text}");
        }
    }

    #[test]
    fn find_by_pronunciation_returns_the_words_that_a_simplified_one_stands_for() {
        let model = build_with_sounds(&[
            ("o-O.r-R.ch-k.e-E.s-s.t-t.r-R.e-#", None),
            ("k-k.a-a.k-k.i-i", None),
            ("v-v.a-a.l-l.i-i.d-d.a-a.t-s.i-j.on-§", None),
            ("l-l.a-a.s-#", None),
        ]);
        let cases: [(&str, &[&str]); 4] = [
            ("orkestre", &["orchestre"]),
            ("lorkestre", &["l'orchestre"]),
            ("lkaki", &[]),
            ("validations", &[]),
        ];

        for (typed, expected) in cases {
            let found =
                find_by_pronunciation(typed, &model.dictionary(), &model.pronouncer()).unwrap();
            let actual: Vec<_> = found.iter().map(|similar| &similar.text).collect();

            assert_eq!(actual, expected, "{typed}");
        }
    }

    /// Builds a model from words written with the graphemes of Lexique-Infra. Each
    /// verb comes with its infinitive and its mood.
    pub fn build_with_sounds(words: &[(&str, Option<(&str, Mood)>)]) -> Model {
        let split = |association: &str| split_graphemes(association).unwrap();
        let lexicon = words
            .iter()
            .map(|(association, form)| build_word(&split(association), *form))
            .collect();
        let graphemes: Vec<_> = words
            .iter()
            .map(|(association, _)| split(association))
            .collect();
        let sources = ModelSources {
            sentences: vec!["Oui.".to_owned()],
            lexicon,
            // The model leaves out the words with a rare grapheme.
            graphemes: vec![graphemes; MIN_GRAPHEME_COUNT].concat(),
            ..ModelSources::default()
        };
        build_model(Connection::open_in_memory().unwrap(), &sources).unwrap()
    }

    fn build_word(graphemes: &[Grapheme], form: Option<(&str, Mood)>) -> (String, LexiconWord) {
        let form = form.map(|(infinitive, mood)| VerbForm {
            infinitive: infinitive.to_owned(),
            mood,
            phonemes: graphemes.iter().map(|g| g.sounds.as_str()).collect(),
        });
        let letters = graphemes.iter().map(|grapheme| grapheme.letters.as_str());
        let sounds: String = graphemes
            .iter()
            .map(|grapheme| grapheme.sounds.as_str())
            .collect();
        let word = LexiconWord {
            frequency: 1.0,
            pronunciations: [Pronunciation::from_lexique(&sounds)].into(),
            verb_forms: form.into_iter().collect(),
            ..LexiconWord::default()
        };
        (letters.collect(), word)
    }
}
