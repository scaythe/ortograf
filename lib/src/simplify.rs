//! The simplified spelling, which removes or replaces the letters of a word that
//! a dictionary can restore.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::tokens::{Token, TokenKind, tokenize};
use crate::words::normalize_word;

/// Letters that are simplified when doubled. A double s stays, because it does
/// not sound like a single one: "poisson" and "poison".
const SIMPLIFIED_DOUBLES: &str = "bcdfglmnprtz";
pub const VOWELS: &str = "aeiouy";
/// Shorter words only lose their diacritics, because the other rules would
/// merge too many of them, such as "ah" and "a".
const MIN_SIMPLIFIED_LENGTH: usize = 3;

/// A word in the simplified spelling. Words that share a simplified form are
/// the possible readings of each other.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SimplifiedForm(String);

impl SimplifiedForm {
    /// Simplifies a word, whether it is already partly simplified or not.
    pub fn of(word: &str) -> Self {
        let letters = remove_diacritics(&normalize_word(word));
        if letters.chars().count() < MIN_SIMPLIFIED_LENGTH {
            return Self(letters);
        }
        let letters = replace_greek_digraphs(&letters);
        let letters = remove_silent_h(&letters);
        let letters = replace_y_between_consonants(&letters);
        let letters = shorten_qu(&letters);
        let letters = replace_final_x(&letters);
        Self(simplify_doubles(&letters))
    }

    /// Simplifies the words of a compound, and writes them together.
    pub fn of_compound(tokens: &[Token]) -> Self {
        let joined: String = tokens
            .iter()
            .filter(|token| token.kind == TokenKind::Word)
            .map(|word| Self::of(word.text).0.replace('\'', ""))
            .collect();
        Self::of(&joined)
    }

    /// Simplifies each word of an expression, such as "a priori". Spaces separate
    /// the words, which can be compounds.
    pub fn of_expression<'a>(words: impl IntoIterator<Item = &'a str>) -> Self {
        let forms: Vec<String> = words
            .into_iter()
            .map(|word| Self::of_compound(&tokenize(word)).0)
            .collect();
        Self(forms.join(" "))
    }

    /// Returns what follows an elided word, such as the "l" of "l'homme", at the
    /// start of this form, when the apostrophe is missing.
    pub fn strip_elided(&self, elided: &str) -> Option<Self> {
        let elided = Self::of(&format!("{elided}'"));
        let rest = self.0.strip_prefix(elided.0.trim_end_matches('\''))?;
        (!rest.is_empty()).then(|| Self(rest.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Tells whether a word has accents or other diacritics.
pub fn has_diacritics(word: &str) -> bool {
    let word = normalize_word(word);
    remove_diacritics(&word) != word
}

/// Tells whether a typed word only lacks the diacritics, the apostrophes and the
/// hyphens of a text, as "sale" does for "salé", but not for "salle".
pub fn lacks_only_marks(typed: &str, text: &str) -> bool {
    let mut typed = split_diacritics(typed).into_iter().peekable();
    let text = split_diacritics(text);
    let mut added = text.iter().filter(|c| typed.next_if_eq(*c).is_none());
    added.all(|c| is_combining_mark(*c)) && typed.next().is_none()
}

/// Tells whether two texts only differ by their diacritics, their apostrophes and
/// their hyphens.
pub fn has_same_letters(text: &str, other: &str) -> bool {
    let list_letters = |text: &str| {
        let mut letters = split_diacritics(text);
        letters.retain(|c| !is_combining_mark(*c));
        letters
    };
    list_letters(text) == list_letters(other)
}

/// Tells whether a typed word only lacks the diacritics of a single word, as
/// "sale" does for "salé", but not "lame" for "l'âme".
pub fn lacks_only_diacritics(typed: &str, text: &str) -> bool {
    lacks_only_marks(typed, text) && text.chars().all(char::is_alphabetic)
}

/// Tells whether a vowel of a typed word has a diacritic, but not the same vowel
/// of a text, as in "interessé" and "intéresse", but not in "régles" and
/// "règles". The two must have the same simplified form.
pub fn lacks_typed_diacritics(typed: &str, text: &str) -> bool {
    let typed = find_accented_vowels(typed);
    let text = find_accented_vowels(text);
    typed.iter().zip(text).any(|(typed, text)| *typed && !text)
}

/// Tells, for each vowel of a word, whether it has a diacritic. The u of "qu" is
/// left out, because a simplified spelling can lack it.
fn find_accented_vowels(word: &str) -> Vec<bool> {
    let letters: Vec<char> = split_ligatures(&normalize_word(word))
        .replace("qu", "q")
        .nfc()
        .collect();
    letters
        .into_iter()
        .filter_map(|letter| {
            let base = letter.nfd().next()?;
            VOWELS.contains(base).then_some(base != letter)
        })
        .collect()
}

/// Returns the letters and the diacritics of a text, each diacritic after its
/// letter.
fn split_diacritics(text: &str) -> Vec<char> {
    split_ligatures(&normalize_word(text))
        .nfd()
        .filter(|c| c.is_alphanumeric() || is_combining_mark(*c))
        .collect()
}

/// Also writes the ligatures as two letters, such as "oe" for "œ".
pub(crate) fn remove_diacritics(word: &str) -> String {
    split_ligatures(word)
        .nfd()
        .filter(|letter| !is_combining_mark(*letter))
        .collect()
}

fn split_ligatures(word: &str) -> String {
    word.replace('œ', "oe").replace('æ', "ae")
}

fn replace_greek_digraphs(word: &str) -> String {
    word.replace("ph", "f")
        .replace("th", "t")
        .replace("rh", "r")
}

/// Keeps the h of "ch" and "sh", which changes the sound.
fn remove_silent_h(word: &str) -> String {
    let mut previous = None;
    let mut kept = String::new();
    for letter in word.chars() {
        if letter != 'h' || matches!(previous, Some('c' | 's')) {
            kept.push(letter);
        }
        previous = Some(letter);
    }
    kept
}

/// Replaces the y of "système" and "papy", but not the one of "payer" or
/// "yeux".
fn replace_y_between_consonants(word: &str) -> String {
    let letters: Vec<char> = word.chars().collect();
    let is_vowel = |index: usize| letters.get(index).is_some_and(|l| VOWELS.contains(*l));
    letters
        .iter()
        .enumerate()
        .map(|(index, letter)| match letter {
            'y' if index > 0 && !is_vowel(index - 1) && !is_vowel(index + 1) => 'i',
            _ => *letter,
        })
        .collect()
}

/// Shortens "qu" before a vowel or an apostrophe.
fn shorten_qu(word: &str) -> String {
    let mut shortened = word.to_owned();
    for next in VOWELS.chars().chain(['\'']) {
        shortened = shortened.replace(&format!("qu{next}"), &format!("q{next}"));
    }
    shortened
}

fn replace_final_x(word: &str) -> String {
    match word.strip_suffix('x') {
        Some(start) => format!("{start}s"),
        None => word.to_owned(),
    }
}

/// Leaves longer runs of a letter, such as "www", which are not spellings.
fn simplify_doubles(word: &str) -> String {
    let letters: Vec<char> = word.chars().collect();
    let mut simplified = String::new();
    for run in letters.chunk_by(|letter, next| letter == next) {
        let kept = if is_simplified_double(&simplified, run) {
            &run[1..]
        } else {
            run
        };
        simplified.extend(kept);
    }
    simplified
}

/// Tells whether a run of the same letter after others loses one. A double l
/// after an i often sounds like a y: "fille" is not "file".
fn is_simplified_double(before: &str, run: &[char]) -> bool {
    match run {
        ['l', 'l'] => !before.ends_with('i'),
        [letter, _] => SIMPLIFIED_DOUBLES.contains(*letter),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_applies_each_rule() {
        let cases = [
            ("être", "etre"),
            ("cœur", "coeur"),
            ("appartement", "apartement"),
            ("poisson", "poisson"),
            ("fille", "fille"),
            ("salle", "sale"),
            ("philosophie", "filosofie"),
            ("bibliothèque", "biblioteqe"),
            ("homme", "ome"),
            ("chat", "chat"),
            ("système", "sisteme"),
            ("payer", "payer"),
            ("yeux", "yeus"),
            ("quelque", "qelqe"),
            ("qu'", "q'"),
            ("qu’", "q'"),
            ("cinq", "cinq"),
            ("deux", "deus"),
            ("ppp", "ppp"),
            ("Été", "ete"),
        ];

        for (word, expected) in cases {
            assert_eq!(SimplifiedForm::of(word).as_str(), expected, "{word}");
        }
    }

    #[test]
    fn of_only_removes_the_diacritics_of_short_words() {
        for (word, expected) in [("ah", "ah"), ("là", "la"), ("à", "a"), ("", "")] {
            assert_eq!(SimplifiedForm::of(word).as_str(), expected, "{word}");
        }
    }

    #[test]
    fn lacks_only_marks_ignores_the_marks_of_the_text() {
        let cases = [
            ("sale", "salé", true),
            ("sale", "salle", false),
            ("lame", "l'âme", true),
            ("oeuvre", "œuvre", true),
            ("peutetre", "peut-être", true),
            ("pris", "prix", false),
            ("salé", "sale", false),
            ("hélene", "hélène", true),
            ("hèlene", "hélène", false),
            ("sale", "sales", false),
            ("sales", "sale", false),
        ];

        for (typed, text, expected) in cases {
            assert_eq!(lacks_only_marks(typed, text), expected, "{typed} {text}");
        }
    }

    #[test]
    fn has_same_letters_ignores_the_marks() {
        for (text, other, expected) in [
            ("sale", "salé", true),
            ("régles", "Règles", true),
            ("lame", "l'âme", true),
            ("oeuvre", "œuvre", true),
            ("sale", "salle", false),
        ] {
            assert_eq!(has_same_letters(text, other), expected, "{text} {other}");
        }
    }

    #[test]
    fn lacks_only_diacritics_requires_a_single_word() {
        for (typed, text, expected) in [
            ("sale", "salé", true),
            ("sale", "salle", false),
            ("lame", "l'âme", false),
            ("peutetre", "peut-être", false),
        ] {
            assert_eq!(
                lacks_only_diacritics(typed, text),
                expected,
                "{typed} {text}"
            );
        }
    }

    #[test]
    fn lacks_typed_diacritics_compares_each_vowel() {
        let cases = [
            ("interessé", "intéresse", true),
            ("interessé", "intéressé", false),
            ("régles", "règles", false),
            ("régles", "réglés", false),
            ("chapître", "chapitre", true),
            ("qelqé", "quelque", true),
            ("aprétée", "apprêtée", false),
            ("lété", "l'été", false),
            ("sale", "salle", false),
            ("e\u{301}te", "ete", true),
            ("", "", false),
        ];

        for (typed, text, expected) in cases {
            assert_eq!(
                lacks_typed_diacritics(typed, text),
                expected,
                "{typed} {text}"
            );
        }
    }

    #[test]
    fn strip_elided_finds_the_rest_of_the_form() {
        let cases = [
            ("lome", "l", Some("ome")),
            ("qil", "qu", Some("il")),
            ("l", "l", None),
            ("mer", "l", None),
        ];

        for (word, elided, expected) in cases {
            let actual = SimplifiedForm::of(word).strip_elided(elided);

            assert_eq!(
                actual.as_ref().map(SimplifiedForm::as_str),
                expected,
                "{word}"
            );
        }
    }
}
