//! The capitals and the apostrophes of a word.

/// Writes a word in lowercase, with straight apostrophes.
pub fn normalize_word(text: &str) -> String {
    text.to_lowercase().replace('’', "'")
}

/// Gives to a word the initial capital and the apostrophe of the typed one.
pub fn copy_style(typed: &str, word: &str) -> String {
    let word = copy_apostrophe(typed, word);
    if typed.starts_with(char::is_uppercase) {
        return capitalize(&word);
    }
    word
}

fn copy_apostrophe(typed: &str, word: &str) -> String {
    if typed.contains('’') {
        return word.replace('\'', "’");
    }
    word.to_owned()
}

pub fn capitalize(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |initial| {
        initial.to_uppercase().chain(letters).collect()
    })
}
