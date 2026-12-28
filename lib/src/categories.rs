//! The grammatical categories of the words.

use std::collections::BTreeMap;

/// Words that appear in the same places of a sentence, such as the infinitives
/// or the masculine plural nouns.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Category(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CategoryId(pub u32);

impl Category {
    /// Reads the columns of Lexique. `verb_forms` lists the forms that a word can
    /// be, such as "ind:pre:3s;imp:pre:2s;". It is empty for a word that is not a
    /// verb.
    pub fn from_lexique(
        part_of_speech: &str,
        gender: &str,
        number: &str,
        verb_forms: &str,
    ) -> Self {
        let has_form = |name: &str| verb_forms.split(';').any(|form| form.starts_with(name));
        if has_form("inf") {
            return Self("infinitive".to_owned());
        }
        if has_form("par:pas") {
            return Self(format!("past participle {gender}{number}"));
        }
        if has_form("par:pre") {
            return Self("present participle".to_owned());
        }
        if let Some(person) = find_person(verb_forms) {
            return Self(format!("verb {person}"));
        }
        Self(format!("{part_of_speech} {gender}{number}"))
    }
}

/// Returns the person of the first form of a verb, such as "3s".
fn find_person(verb_forms: &str) -> Option<&str> {
    let (first, _) = verb_forms.split_once(';')?;
    first.rsplit(':').next()
}

/// Returns the category that a word has most often, from its frequency in each
/// one.
pub fn find_main_category(frequencies: &BTreeMap<Category, f64>) -> Option<&Category> {
    let main = frequencies.iter().max_by(|(_, a), (_, b)| a.total_cmp(b));
    main.map(|(category, _)| category)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_lexique_groups_the_words_that_appear_in_the_same_places() {
        for (columns, expected) in [
            (["VER", "", "", "inf;"], "infinitive"),
            (["AUX", "", "", "inf;"], "infinitive"),
            (["VER", "m", "s", "par:pas;"], "past participle ms"),
            (["VER", "", "", "par:pre;"], "present participle"),
            (["VER", "", "", "imp:pre:2s;ind:pre:3s;"], "verb 2s"),
            (["NOM", "f", "p", ""], "NOM fp"),
            (["PRE", "", "", ""], "PRE "),
        ] {
            let [part_of_speech, gender, number, verb_forms] = columns;

            let actual = Category::from_lexique(part_of_speech, gender, number, verb_forms);

            assert_eq!(actual, Category(expected.to_owned()));
        }
    }

    #[test]
    fn find_main_category_returns_the_most_frequent_one() {
        let read = |name: &str| Category(name.to_owned());
        let frequencies = [(read("NOM ms"), 2.0), (read("ADJ ms"), 5.0)].into();

        assert_eq!(find_main_category(&frequencies), Some(&read("ADJ ms")));
    }

    #[test]
    fn find_main_category_finds_nothing_for_a_word_without_category() {
        assert_eq!(find_main_category(&BTreeMap::new()), None);
    }
}
