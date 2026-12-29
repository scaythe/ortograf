//! Compares the endings of the forms of a verb.

use anyhow::Result;

use crate::dictionary::Dictionary;
use crate::tokens::APOSTROPHES;
use crate::words::normalize_word;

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
