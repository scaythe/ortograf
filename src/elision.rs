//! The words that lose their last vowel before another one, such as the "l" of
//! "l'homme".

use crate::simplify::{SimplifiedForm, VOWELS};

/// The words that an apostrophe can end, in place of their last vowel.
pub const ELIDED_WORDS: [&str; 13] = [
    "c", "d", "j", "l", "m", "n", "s", "t", "qu", "jusqu", "lorsqu", "puisqu", "quoiqu",
];

/// Writes an elided word before this one, if it allows it.
pub fn elide_before(elided: &str, word: &str) -> Option<String> {
    allows_elision(word).then(|| format!("{elided}'{word}"))
}

/// Tells whether the word before this one can be elided. An h prevents it in
/// some words, which the dictionary does not tell.
fn allows_elision(word: &str) -> bool {
    let form = SimplifiedForm::of(word);
    word.starts_with('h') || form.as_str().starts_with(|letter| VOWELS.contains(letter))
}
