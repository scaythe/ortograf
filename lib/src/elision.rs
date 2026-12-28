//! The words that lose their last vowel before another one, such as the "l" of
//! "l'homme".

use crate::simplify::{SimplifiedForm, VOWELS};

/// The words that an apostrophe can end, in place of their last vowel.
pub const ELIDED_WORDS: [&str; 13] = [
    "c", "d", "j", "l", "m", "n", "s", "t", "qu", "jusqu", "lorsqu", "puisqu", "quoiqu",
];

/// Writes an elided word before this one, if it allows it.
pub fn elide_before(elided: &str, word: &str) -> Option<String> {
    allows_elision(elided, word).then(|| format!("{elided}'{word}"))
}

/// Tells whether `elided` can come before `word`. "ce" only loses its vowel
/// before an e, as in "c'est", "c'était" and "c'en". An h prevents the elision
/// in some words, which the dictionary does not tell.
fn allows_elision(elided: &str, word: &str) -> bool {
    let form = SimplifiedForm::of(word);
    if elided == "c" {
        return form.as_str().starts_with('e');
    }
    word.starts_with('h') || form.as_str().starts_with(|letter| VOWELS.contains(letter))
}

/// Returns what follows an elided word, whose "qu" can be typed "q".
pub fn strip_elided<'a>(word: &'a str, elided: &str) -> Option<&'a str> {
    word.strip_prefix(elided)
        .or_else(|| word.strip_prefix(&elided.replace("qu", "q")))
        .filter(|rest| !rest.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elide_before_requires_a_vowel_that_allows_the_elision() {
        let cases = [
            ("l", "homme", Some("l'homme")),
            ("l", "chat", None),
            ("d", "à", Some("d'à")),
            ("c", "était", Some("c'était")),
            ("c", "à", None),
        ];

        for (elided, word, expected) in cases {
            assert_eq!(elide_before(elided, word).as_deref(), expected, "{word}");
        }
    }
}
