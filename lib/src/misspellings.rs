//! Finds the sentences that hold misspelled words. A model built from them would
//! take these words for correct ones.

use std::collections::HashMap;

use crate::counts::{CountedEntry, EntryKind, SequenceCounts, count_sequences};
use crate::model::Lexicon;
use crate::simplify::remove_diacritics;
use crate::statistics::EntryId;
use crate::tokens::{Token, tokenize};

/// From this ratio on, a word or a pair of words is much more frequent than
/// another one.
const MIN_RATIO: u32 = 10;

/// Returns the sentences without a misspelled word.
pub fn find_correct_sentences<'a>(sentences: &'a [String], lexicon: &Lexicon) -> Vec<&'a String> {
    let counts = count_sequences(sentences);
    let finder = MisspellingFinder::new(&counts, lexicon);
    sentences
        .iter()
        .filter(|text| !finder.has_misspelling(text))
        .collect()
}

struct MisspellingFinder<'a> {
    counts: &'a SequenceCounts,
    lexicon: &'a Lexicon,
    /// The words of the lexicon that each word can stand for.
    corrections: HashMap<EntryId, Vec<&'a CountedEntry>>,
}

impl<'a> MisspellingFinder<'a> {
    fn new(counts: &'a SequenceCounts, lexicon: &'a Lexicon) -> Self {
        Self {
            counts,
            lexicon,
            corrections: find_corrections(counts, lexicon),
        }
    }

    fn has_misspelling(&self, text: &str) -> bool {
        tokenize(text)
            .split_inclusive(Token::ends_sentence)
            .any(|sentence| self.has_misspelled_entry(&self.counts.list_entries(sentence)))
    }

    fn has_misspelled_entry(&self, sentence: &[&CountedEntry]) -> bool {
        (1..sentence.len()).any(|index| {
            let after = sentence.get(index + 1).copied();
            self.is_misspelled(sentence[index - 1], sentence[index], after)
        })
    }

    /// Tells whether a word of the lexicon that only differs by its diacritics is
    /// much more frequent. When the lexicon has the two words, only their
    /// frequencies next to the words around count, and there must be a word or a
    /// mark on both sides.
    fn is_misspelled(
        &self,
        before: &CountedEntry,
        word: &CountedEntry,
        after: Option<&CountedEntry>,
    ) -> bool {
        let Some(corrections) = self.corrections.get(&word.id) else {
            return false;
        };
        if !self.lexicon.contains_key(&word.text) {
            return corrections
                .iter()
                .any(|correction| is_much_more_frequent(correction.count, word.count));
        }
        let Some(after) = after else {
            return false;
        };
        // "coté" is a word, but not in "à coté de".
        corrections.iter().any(|correction| {
            self.is_better_pair([before, correction], [before, word])
                && self.is_better_pair([correction, after], [word, after])
        })
    }

    fn is_better_pair(&self, pair: [&CountedEntry; 2], other: [&CountedEntry; 2]) -> bool {
        is_much_more_frequent(self.counts.count_pair(pair), self.counts.count_pair(other))
    }
}

fn find_corrections<'a>(
    counts: &'a SequenceCounts,
    lexicon: &Lexicon,
) -> HashMap<EntryId, Vec<&'a CountedEntry>> {
    let mut correct_words: HashMap<String, Vec<&CountedEntry>> = HashMap::new();
    for entry in &counts.entries {
        if lexicon.contains_key(&entry.text) {
            let letters = remove_diacritics(&entry.text);
            correct_words.entry(letters).or_default().push(entry);
        }
    }

    let mut corrections = HashMap::new();
    for entry in &counts.entries {
        if entry.kind == EntryKind::Word && !entry.is_name() {
            corrections.insert(entry.id, list_corrections(&entry.text, &correct_words));
        }
    }
    corrections
}

/// Lists the words that a word can stand for, among correct words grouped by
/// their letters without diacritics.
fn list_corrections<'a>(
    word: &str,
    correct_words: &HashMap<String, Vec<&'a CountedEntry>>,
) -> Vec<&'a CountedEntry> {
    let same_letters = correct_words.get(&remove_diacritics(word));
    same_letters
        .into_iter()
        .flatten()
        .filter(|correct| can_be_misspelling(word, &correct.text))
        .copied()
        .collect()
}

/// Tells whether a word can be a misspelling of another one with the same
/// letters. "mange" and "mangé" are two forms of a verb, and "connait" is a
/// correct spelling of "connaît".
fn can_be_misspelling(word: &str, other: &str) -> bool {
    word != other && word != apply_1990_spelling(other) && !have_two_verb_endings(word, other)
}

/// Applies the rules of 1990 that move or remove diacritics.
fn apply_1990_spelling(word: &str) -> String {
    word.replace("guï", "güi")
        .replace("guë", "güe")
        .replace('î', "i")
        .replace('û', "u")
}

fn have_two_verb_endings(word: &str, other: &str) -> bool {
    let ends_with = |word: &str, letter: char| word.trim_end_matches('s').ends_with(letter);
    ends_with(word, 'e') && ends_with(other, 'é') || ends_with(word, 'é') && ends_with(other, 'e')
}

fn is_much_more_frequent(count: u32, other: u32) -> bool {
    count >= MIN_RATIO * other
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::build_word;

    #[test]
    fn find_correct_sentences_leaves_out_a_word_much_rarer_than_a_word_of_the_lexicon() {
        let lexicon = ["déjà", "connaît", "ambiguïté", "décroché"];

        for (word, usual_word, usual_count, expected) in [
            ("déja", "déjà", 10, false),
            ("déja", "déjà", 9, true),
            // The lexicon lacks the usual word.
            ("éxact", "exact", 10, true),
            ("connait", "connaît", 10, true),
            ("ambigüité", "ambiguïté", 10, true),
            // Lexique lacks many forms of verbs.
            ("décroche", "décroché", 10, true),
        ] {
            let actual = keeps(word, usual_word, usual_count, &lexicon);

            assert_eq!(actual, expected, "{word} {usual_count}");
        }
    }

    #[test]
    fn find_correct_sentences_only_keeps_a_rare_word_that_is_a_name() {
        for (word, expected) in [("Elise", true), ("elise", false)] {
            let actual = keeps(word, "élise", 30, &["élise"]);

            assert_eq!(actual, expected, "{word}");
        }
    }

    #[test]
    fn find_correct_sentences_compares_a_word_of_the_lexicon_with_others_in_its_context() {
        let lexicon = ["il", "est", "à", "coté", "côté", "de", "en", "bourse"];
        let usual = ["Il est à côté de Tom."; 10];

        for (sentence, expected) in [
            ("Il est à coté de Tom.", false),
            ("Il est coté en bourse.", true),
            // Only one of the two words around calls for "côté".
            ("Il est à coté en bourse.", true),
        ] {
            let sentences = write_sentences(&[&usual[..], &[sentence]].concat());

            let actual = find_correct_sentences(&sentences, &build_lexicon(&lexicon));

            let is_kept = actual.iter().any(|kept| *kept == sentence);
            assert_eq!(is_kept, expected, "{sentence}");
        }
    }

    #[test]
    fn find_correct_sentences_checks_the_last_word_of_a_sentence_without_punctuation() {
        let lexicon = build_lexicon(&["un", "déjà", "à", "coté", "côté"]);
        let usual = [["Un déjà."; 10], ["À côté."; 10]].concat();

        for (sentence, expected) in [
            ("Un déja", false),
            // No word after "coté" can call for "côté".
            ("À coté", true),
        ] {
            let sentences = write_sentences(&[&usual[..], &[sentence]].concat());

            let actual = find_correct_sentences(&sentences, &lexicon);

            let is_kept = actual.iter().any(|kept| *kept == sentence);
            assert_eq!(is_kept, expected, "{sentence}");
        }
    }

    #[test]
    fn find_correct_sentences_accepts_no_sentence() {
        assert!(find_correct_sentences(&[], &build_lexicon(&["oui"])).is_empty());
    }

    /// Tells whether a sentence with this word is kept, among others with the
    /// usual word.
    fn keeps(word: &str, usual_word: &str, usual_count: usize, lexicon: &[&str]) -> bool {
        let rare = [
            format!("Un {word}."),
            format!("Le {word}."),
            format!("Ce {word}."),
        ];
        let usual = vec![format!("Un {usual_word}."); usual_count * rare.len()];
        let sentences = [&usual[..], &rare].concat();
        let correct = find_correct_sentences(&sentences, &build_lexicon(lexicon));
        rare.iter().all(|sentence| correct.contains(&sentence))
    }

    fn write_sentences(sentences: &[&str]) -> Vec<String> {
        sentences.iter().map(|text| text.to_string()).collect()
    }

    fn build_lexicon(words: &[&str]) -> Lexicon {
        words
            .iter()
            .map(|word| (word.to_string(), build_word(1.0)))
            .collect()
    }
}
