//! Writes the capitals of the sentences.

use crate::readings::capitalize;
use crate::tokens::{Token, TokenKind};

/// What can come between the start of a sentence and its first word.
const OPENING_MARKS: &str = "«“\"([¿¡*";
/// Abbreviations whose period does not end a sentence.
const ABBREVIATIONS: [&str; 7] = ["etc", "cf", "ex", "p", "m", "mm", "av"];

/// Gives a capital to the first word of each sentence. `texts` holds the
/// corrected text of each token.
///
/// A sentence starts with the text, after its final punctuation, and with a
/// paragraph. The first word stays as it is after a line that ends with a comma
/// or a colon, such as the greeting of a letter, and in a list or a title,
/// whose mark comes before it.
pub fn capitalize_sentences(tokens: &[Token], texts: &[String]) -> Vec<String> {
    let mut capitalized = Vec::with_capacity(texts.len());
    let mut starts_sentence = true;
    for (index, (token, text)) in tokens.iter().zip(texts).enumerate() {
        if starts_sentence && token.kind == TokenKind::Word {
            capitalized.push(capitalize(text));
        } else {
            capitalized.push(text.clone());
        }
        starts_sentence = match token.kind {
            TokenKind::Space => starts_sentence || starts_after_space(tokens, index),
            TokenKind::Mark => starts_sentence && OPENING_MARKS.contains(token.text),
            TokenKind::Word | TokenKind::Verbatim | TokenKind::Italic | TokenKind::Code => false,
        };
    }
    capitalized
}

/// Tells whether a sentence starts after this space.
fn starts_after_space(tokens: &[Token], space: usize) -> bool {
    let (before, rest) = tokens.split_at(space);
    let Some((last, before)) = before.split_last() else {
        return true;
    };
    match last.text {
        "!" | "?" => true,
        "." => !follows_abbreviation(before) && !follows_list_number(before),
        "," | ":" | ";" => false,
        _ => rest[0].ends_paragraph(),
    }
}

/// Tells whether the period after these tokens belongs to an abbreviation or
/// to an ellipsis.
fn follows_abbreviation(before: &[Token]) -> bool {
    before.last().is_some_and(|token| {
        token.text == "." || ABBREVIATIONS.contains(&token.text.to_lowercase().as_str())
    })
}

/// Tells whether the period after these tokens is the one of "1." at the start
/// of a line.
fn follows_list_number(before: &[Token]) -> bool {
    let Some((number, before)) = before.split_last() else {
        return false;
    };
    let starts_line = before.last().is_none_or(|token| token.text.contains('\n'));
    starts_line && number.text.starts_with(|c: char| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::tokenize;

    #[test]
    fn capitalize_sentences_only_changes_the_first_words() {
        let cases = [
            ("un mot. deux ? trois", "Un mot. Deux ? Trois"),
            ("un\n\ndeux", "Un\n\nDeux"),
            ("un\ndeux", "Un\ndeux"),
            ("bonjour,\n\nvoici", "Bonjour,\n\nvoici"),
            ("voici :\n\nun", "Voici :\n\nun"),
            ("- un\n- deux", "- un\n- deux"),
            ("1. un\n2. deux", "1. un\n2. deux"),
            ("en 2019. puis", "En 2019. Puis"),
            ("« où ? » dit", "« Où ? » dit"),
            ("un, etc. puis", "Un, etc. puis"),
            ("un... deux", "Un... deux"),
            ("`un` deux", "`un` deux"),
            ("", ""),
        ];

        for (text, expected) in cases {
            let tokens = tokenize(text);
            let texts: Vec<_> = tokens.iter().map(|token| token.text.to_owned()).collect();

            let actual = capitalize_sentences(&tokens, &texts).concat();

            assert_eq!(actual, expected);
        }
    }
}
