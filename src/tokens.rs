//! Splits a text into the words to correct and the parts to leave as they are.

use std::sync::LazyLock;

use regex::Regex;

/// Code between backquotes, a space, a run of other characters, or a lone
/// backquote.
static CHUNK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)```.*?```|`[^`\n]+`|\s+|[^\s`]+|`").unwrap());

/// Marks of an address, a path, an option, an identifier or a file name.
static TECHNICAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[/\\_@=<>{}|$#~^+]|\d\p{L}|\p{L}\d|\p{L}\.\p{L}|^-|\p{Ll}\p{Lu}").unwrap()
});

/// A word, with the apostrophe of an elision, a number, or another character.
static PIECE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}+['’]?|\d+|.").unwrap());

const SURROUNDING_PUNCTUATION: &str = "()[]«»“”\"'’,;:.!?…*_";
const APOSTROPHES: [char; 2] = ['\'', '’'];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// A word, or an elided word with its apostrophe, such as "l'".
    Word,
    /// Code, an address, a path, an identifier or an acronym.
    Verbatim,
    /// A punctuation mark or a number.
    Mark,
    Space,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token<'a> {
    pub text: &'a str,
    pub kind: TokenKind,
}

impl Token<'_> {
    pub fn ends_sentence(&self) -> bool {
        match self.kind {
            TokenKind::Mark => matches!(self.text, "." | "!" | "?" | "…"),
            TokenKind::Space => self.text.matches('\n').count() > 1,
            TokenKind::Word | TokenKind::Verbatim => false,
        }
    }
}

/// Splits a text into tokens. Their texts, joined, give the whole text back.
pub fn tokenize(text: &str) -> Vec<Token<'_>> {
    CHUNK
        .find_iter(text)
        .flat_map(|chunk| tokenize_chunk(chunk.as_str()))
        .collect()
}

fn tokenize_chunk(chunk: &str) -> Vec<Token<'_>> {
    if chunk.starts_with(char::is_whitespace) {
        return vec![token(chunk, TokenKind::Space)];
    }
    if chunk.len() > 1 && chunk.starts_with('`') {
        return vec![token(chunk, TokenKind::Verbatim)];
    }
    let core = chunk.trim_matches(|c| SURROUNDING_PUNCTUATION.contains(c));
    if !TECHNICAL.is_match(core) {
        return split_pieces(chunk);
    }
    let start = chunk.len()
        - chunk
            .trim_start_matches(|c| SURROUNDING_PUNCTUATION.contains(c))
            .len();
    let end = start + core.len();
    let mut tokens = split_pieces(&chunk[..start]);
    tokens.push(token(core, TokenKind::Verbatim));
    tokens.extend(split_pieces(&chunk[end..]));
    tokens
}

fn split_pieces(chunk: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut position = 0;
    while let Some(piece) = PIECE.find_at(chunk, position) {
        let text = remove_closing_quote(piece.as_str(), &chunk[piece.end()..]);
        tokens.push(token(text, classify_piece(text)));
        position = piece.start() + text.len();
    }
    tokens
}

/// Leaves out the apostrophe that ends a word without eliding it, as in
/// 'mot'.
fn remove_closing_quote<'a>(piece: &'a str, rest: &str) -> &'a str {
    let word = piece.trim_end_matches(APOSTROPHES);
    if word.is_empty() || rest.starts_with(char::is_alphabetic) {
        return piece;
    }
    word
}

fn classify_piece(text: &str) -> TokenKind {
    if !text.starts_with(char::is_alphabetic) {
        return TokenKind::Mark;
    }
    if is_acronym(text) {
        return TokenKind::Verbatim;
    }
    TokenKind::Word
}

fn is_acronym(text: &str) -> bool {
    let word = text.trim_end_matches(APOSTROPHES);
    word.chars().count() > 1 && word.chars().all(char::is_uppercase)
}

fn token(text: &str, kind: TokenKind) -> Token<'_> {
    Token { text, kind }
}

#[cfg(test)]
mod tests {
    use super::TokenKind::{Mark, Verbatim, Word};
    use super::*;

    #[test]
    fn tokenize_classifies_the_parts_of_a_text() {
        let cases = [
            ("l'été", vec![("l'", Word), ("été", Word)]),
            ("'mot'", vec![("'", Mark), ("mot", Word), ("'", Mark)]),
            (
                "peut-etre",
                vec![("peut", Word), ("-", Mark), ("etre", Word)],
            ),
            (
                "l'`a b`",
                vec![("l", Word), ("'", Mark), ("`a b`", Verbatim)],
            ),
            (
                "(src/main.rs).",
                vec![
                    ("(", Mark),
                    ("src/main.rs", Verbatim),
                    (")", Mark),
                    (".", Mark),
                ],
            ),
            ("https://a.fr", vec![("https://a.fr", Verbatim)]),
            ("--help", vec![("--help", Verbatim)]),
            ("l'API", vec![("l'", Word), ("API", Verbatim)]),
            ("12", vec![("12", Mark)]),
            ("", vec![]),
        ];

        for (text, expected) in cases {
            let actual: Vec<_> = tokenize(text).iter().map(|t| (t.text, t.kind)).collect();
            assert_eq!(actual, expected, "{text}");
        }
    }

    #[test]
    fn tokenize_keeps_the_whole_text() {
        let text = "« Où ? » l’`été`…\n\n```\nlet a = 1;\n```\n\t`seul 'q' d'";

        let actual: String = tokenize(text).iter().map(|token| token.text).collect();

        assert_eq!(actual, text);
    }
}
