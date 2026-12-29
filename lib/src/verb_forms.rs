//! Compares the forms of a verb.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;

use crate::dictionary::Dictionary;
use crate::model::Lexicon;
use crate::tokens::APOSTROPHES;
use crate::words::normalize_word;

/// A form of a verb, without its person, its gender and its number.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct VerbForm {
    pub infinitive: String,
    pub mood: Mood,
    /// The sounds in the notation of Lexique. They separate "mangeait" from
    /// "mangé", which have the same simplified pronunciation.
    pub phonemes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mood {
    Infinitive,
    PastParticiple,
    PresentParticiple,
    /// Any form that has a person.
    Conjugated,
}

impl Mood {
    /// Reads a form in the notation of Lexique, such as "par:pas" or
    /// "ind:pre:3s".
    pub fn from_lexique(form: &str) -> Self {
        match form {
            "inf" => Self::Infinitive,
            "par:pas" => Self::PastParticiple,
            "par:pre" => Self::PresentParticiple,
            _ => Self::Conjugated,
        }
    }
}

/// Returns the pairs of forms of a same verb that sound the same, when the second
/// one has another mood, such as "mangé" and "manger". Two forms of the same
/// mood, such as "mangé" and "mangée", only differ by their agreement.
pub fn find_homophones(lexicon: &Lexicon) -> BTreeSet<(&str, &str)> {
    let mut homophones = BTreeSet::new();
    for forms in group_by_sound(lexicon).values() {
        for (text, moods) in forms {
            let others = forms.iter().filter(|(_, others)| adds_mood(moods, others));
            homophones.extend(others.map(|(other, _)| (*text, *other)));
        }
    }
    homophones
}

/// Tells whether a form has another mood than a typed one. Two past participles
/// can only differ by their agreement, even if one of them is also a conjugated
/// form, as "farcis" is.
fn adds_mood(typed: &BTreeSet<Mood>, other: &BTreeSet<Mood>) -> bool {
    let is_participle = |moods: &BTreeSet<Mood>| moods.contains(&Mood::PastParticiple);
    let are_participles = is_participle(typed) && is_participle(other);
    !are_participles && !other.is_subset(typed)
}

/// The moods of some words.
type Moods<'a> = BTreeMap<&'a str, BTreeSet<Mood>>;

/// Groups the forms of each infinitive that have the same phonemes.
fn group_by_sound(lexicon: &Lexicon) -> BTreeMap<(&str, &str), Moods<'_>> {
    let mut groups: BTreeMap<_, Moods> = BTreeMap::new();
    for (text, word) in lexicon {
        for form in &word.verb_forms {
            let group = groups.entry((form.infinitive.as_str(), form.phonemes.as_str()));
            let moods = group.or_default().entry(text).or_default();
            moods.insert(form.mood);
        }
    }
    groups
}

/// Returns the end of a form of a verb that another one replaces, such as "é" in
/// "mangé" for "manger".
pub fn find_ending<'a>(form: &'a str, other: &str) -> &'a str {
    let pairs = form.chars().zip(other.chars());
    let common = pairs.take_while(|(letter, other)| letter == other);
    let start: usize = common.map(|(letter, _)| letter.len_utf8()).sum();
    &form[start..]
}

/// Returns the texts that replace the typed ending of a verb, because another one
/// is a form of the same verb with an ending closer to it. For "manjé", "manger"
/// is one of them when "mangé" is among the texts.
pub fn find_texts_with_other_ending<'a>(
    typed: &str,
    texts: &[&'a str],
    dictionary: &Dictionary,
) -> Result<Vec<&'a str>> {
    let forms = texts
        .iter()
        .map(|text| read_form(typed, text, dictionary))
        .collect::<Result<Vec<_>>>()?;
    let has_closer_form = |form: &Form| forms.iter().any(|other| form.is_replaced_by(other));
    Ok(forms
        .iter()
        .filter(|form| has_closer_form(form))
        .map(|form| form.text)
        .collect())
}

struct Form<'a> {
    text: &'a str,
    /// The verbs that the text can be a form of.
    infinitives: Vec<String>,
    /// The number of letters at the end that the typed word also has there.
    typed_ending: usize,
}

impl Form<'_> {
    fn is_replaced_by(&self, other: &Form) -> bool {
        let is_same_verb = |infinitive: &String| other.infinitives.contains(infinitive);
        other.typed_ending > self.typed_ending && self.infinitives.iter().any(is_same_verb)
    }
}

fn read_form<'a>(typed: &str, text: &'a str, dictionary: &Dictionary) -> Result<Form<'a>> {
    // An elided word can come before the verb, as in "j'aimais".
    let verb = text.rsplit(APOSTROPHES).next().unwrap_or(text);
    Ok(Form {
        text,
        infinitives: dictionary.find_infinitives(verb)?,
        typed_ending: count_common_ending(&normalize_word(typed), text),
    })
}

fn count_common_ending(word: &str, other: &str) -> usize {
    let pairs = word.chars().rev().zip(other.chars().rev());
    pairs.take_while(|(letter, other)| letter == other).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::build_with_verbs;

    #[test]
    fn find_homophones_leaves_out_the_agreements() {
        use Mood::{Conjugated, Infinitive, PastParticiple};
        let forms: [(&str, &str, &str, &[Mood]); 11] = [
            ("manger", "manger", "m@Ze", &[Infinitive]),
            ("mangé", "manger", "m@Ze", &[PastParticiple]),
            ("mangée", "manger", "m@Ze", &[PastParticiple]),
            ("mangeait", "manger", "m@ZE", &[Conjugated]),
            ("mangeais", "manger", "m@ZE", &[Conjugated]),
            ("prit", "prendre", "pRi", &[Conjugated]),
            ("pris", "prendre", "pRi", &[Conjugated, PastParticiple]),
            ("farcies", "farcir", "faRsi", &[PastParticiple]),
            ("farcis", "farcir", "faRsi", &[Conjugated, PastParticiple]),
            ("lu", "lire", "ly", &[PastParticiple]),
            ("lut", "autre", "ly", &[Conjugated]),
        ];
        let mut lexicon = Lexicon::new();
        for (text, infinitive, phonemes, moods) in forms {
            let word = lexicon.entry(text.to_owned()).or_default();
            word.verb_forms = moods
                .iter()
                .map(|mood| VerbForm {
                    infinitive: infinitive.to_owned(),
                    mood: *mood,
                    phonemes: phonemes.to_owned(),
                })
                .collect();
        }

        let actual: Vec<_> = find_homophones(&lexicon).into_iter().collect();

        let expected = [
            ("manger", "mangé"),
            ("manger", "mangée"),
            ("mangé", "manger"),
            ("mangée", "manger"),
            ("prit", "pris"),
        ];
        assert_eq!(actual, expected);
    }

    #[test]
    fn find_ending_starts_at_the_first_other_letter() {
        for (form, other, expected) in [
            ("mangé", "manger", "é"),
            ("connectées", "connecter", "ées"),
            ("fini", "finit", ""),
            ("finit", "fini", "t"),
        ] {
            assert_eq!(find_ending(form, other), expected, "{form} {other}");
        }
    }

    #[test]
    fn find_texts_with_other_ending_compares_the_forms_of_the_same_verb() {
        let model = build_with_verbs(&[
            ("mangé", "manger"),
            ("manger", "manger"),
            ("mangeait", "manger"),
            ("mangeais", "manger"),
            ("aimé", "aimer"),
            ("aimer", "aimer"),
            ("manier", "manier"),
        ]);
        let cases: [(&str, &[&str], &[&str]); 5] = [
            ("manjé", &["mangé", "manger", "manier"], &["manger"]),
            ("manjait", &["mangeais", "mangeait"], &["mangeais"]),
            // No form has the typed ending.
            ("manjè", &["mangé", "manger"], &[]),
            ("Jémé", &["j'aimé", "j'aimer"], &["j'aimer"]),
            ("manjé", &[], &[]),
        ];

        for (typed, texts, expected) in cases {
            let actual = find_texts_with_other_ending(typed, texts, &model.dictionary()).unwrap();

            assert_eq!(actual, expected, "{typed}");
        }
    }
}
