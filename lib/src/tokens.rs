//! Splits a text into the words to correct and the parts to leave as they are.

use std::sync::LazyLock;

use regex::Regex;

use crate::deviations::Deviation;
use crate::elision::ELIDED_WORDS;
use crate::words::normalize_word;

/// A block of code, a run of spaces, or a run of other characters.
static CHUNK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:(?s)```.*?```|\s+|\S+)").unwrap());

/// Marks of an address, a path, an option, an identifier or a file name.
static TECHNICAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[/\\_@=<>{}|$#~^+]|\d\p{L}|\p{L}\d|\p{L}\.\p{L}|^-|\p{Ll}\p{Lu}").unwrap()
});

/// A word, with the apostrophe of an elision, a number, or another character.
static PIECE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}+['’]?|\d+|.").unwrap());

const SURROUNDING_PUNCTUATION: &str = "()[]«»“”\"'’,;:.!?…*";
pub const HYPHEN: &str = "-";
pub(crate) const APOSTROPHES: [char; 2] = ['\'', '’'];

const ITALIC_MARKER: char = '_';
const CODE_MARKER: char = '`';
const DOUBLE_QUOTATION_MARK: char = '"';
/// What can come just before a marker or a `"` that opens, besides a space.
const BEFORE_OPENING: &str = "([{«“\"'’*";
/// What ends a marked word without being part of it. A closing parenthesis is
/// part of a word that holds an opening one.
const AFTER_MARKED_WORD: &str = ",;:.!?…»”\"'’]}*";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// A word, or an elided word with its apostrophe, such as "l'".
    Word,
    /// A block of code, an address, a path, an identifier or an acronym.
    Verbatim,
    /// A word that an underscore precedes, or a text between two of them.
    Italic,
    /// A word that a backquote precedes, or a text between two of them.
    Code,
    /// A text between two `"`, which are part of it.
    Quote,
    /// A punctuation mark or a number.
    Mark,
    Space,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token<'a> {
    pub text: &'a str,
    pub kind: TokenKind,
}

impl<'a> Token<'a> {
    pub fn is_space(&self) -> bool {
        self.kind == TokenKind::Space
    }

    /// Tells whether the token can be a part of a compound.
    pub fn is_word_or_hyphen(&self) -> bool {
        self.kind == TokenKind::Word || self.text == HYPHEN
    }

    pub fn ends_paragraph(&self) -> bool {
        self.is_space() && self.text.matches('\n').count() > 1
    }

    pub fn ends_sentence(&self) -> bool {
        match self.kind {
            TokenKind::Mark => matches!(self.text, "." | "!" | "?" | "…"),
            TokenKind::Space => self.ends_paragraph(),
            TokenKind::Word
            | TokenKind::Verbatim
            | TokenKind::Italic
            | TokenKind::Code
            | TokenKind::Quote => false,
        }
    }

    /// Returns the text of an italic or of a code without its markers.
    pub fn content(&self) -> &'a str {
        let Some(marker) = self.marker() else {
            return self.text;
        };
        let content = self.text.strip_prefix(marker).unwrap_or(self.text);
        content.strip_suffix(marker).unwrap_or(content)
    }

    /// Tells whether only one marker, before the word, marks it.
    pub fn is_marked_once(&self) -> bool {
        self.marker()
            .is_some_and(|marker| !self.text.ends_with(marker))
    }

    fn marker(&self) -> Option<char> {
        match self.kind {
            TokenKind::Italic => Some(ITALIC_MARKER),
            TokenKind::Code => Some(CODE_MARKER),
            TokenKind::Word
            | TokenKind::Verbatim
            | TokenKind::Quote
            | TokenKind::Mark
            | TokenKind::Space => None,
        }
    }
}

/// A token with its text after the correction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorrectedToken<'a> {
    pub token: Token<'a>,
    pub text: String,
    /// What the typed word changed in this text. `None` when the text is not a
    /// correction of its spelling, such as the typed word itself or the text of an
    /// abbreviation.
    pub deviation: Option<Deviation>,
}

/// Splits a text into tokens. Their texts, joined, give the whole text back.
pub fn tokenize(text: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut position = 0;
    while position < text.len() {
        let new_tokens = read_tokens(&text[..position], &text[position..]);
        let length: usize = new_tokens.iter().map(|token| token.text.len()).sum();
        // Without progress, the loop would fill the memory.
        assert!(length > 0, "no token read at byte {position}");
        position += length;
        tokens.extend(new_tokens);
    }
    tokens
}

/// Reads the protected text or the chunk at the start of `rest`.
fn read_tokens<'a>(before: &str, rest: &'a str) -> Vec<Token<'a>> {
    if let Some(protected) = read_protected(before, rest) {
        return vec![protected];
    }
    let chunk = CHUNK.find(rest).expect("the rest is not empty").as_str();
    let holds_whitespace = chunk.contains(char::is_whitespace);
    let end = if holds_whitespace {
        None
    } else {
        find_protected(chunk, rest)
    };
    tokenize_chunk(&chunk[..end.unwrap_or(chunk.len())])
}

/// Finds the protected text that starts inside a chunk, after its first
/// character.
fn find_protected(chunk: &str, rest: &str) -> Option<usize> {
    let positions = chunk.char_indices().map(|(position, _)| position);
    positions
        .skip(1)
        .find(|position| read_protected(&rest[..*position], &rest[*position..]).is_some())
}

/// Reads the quote or the marked text at the start of `rest`.
fn read_protected<'a>(before: &str, rest: &'a str) -> Option<Token<'a>> {
    let can_open = |c: char| c.is_whitespace() || BEFORE_OPENING.contains(c);
    if !before.chars().next_back().is_none_or(can_open) {
        return None;
    }
    read_quote(rest).or_else(|| read_marked(rest))
}

fn read_quote(rest: &str) -> Option<Token<'_>> {
    let content = rest.strip_prefix(DOUBLE_QUOTATION_MARK)?;
    if !content.starts_with(|c: char| !c.is_whitespace() && c != DOUBLE_QUOTATION_MARK) {
        return None;
    }
    let mut marks = content.match_indices(DOUBLE_QUOTATION_MARK);
    let (position, _) = marks.find(|(position, _)| closes_quote(content, *position))?;
    let length = position + 2 * DOUBLE_QUOTATION_MARK.len_utf8();
    Some(token(&rest[..length], TokenKind::Quote))
}

/// Tells whether the `"` at this position closes a quote. After a space, it only
/// does so when it cannot open another one, as on its own line after a pasted
/// text.
fn closes_quote(content: &str, position: usize) -> bool {
    let follows_space = content[..position].ends_with(char::is_whitespace);
    let after = &content[position + DOUBLE_QUOTATION_MARK.len_utf8()..];
    if follows_space {
        return after.is_empty() || after.starts_with(char::is_whitespace);
    }
    !after.starts_with(is_word_character)
}

fn read_marked(rest: &str) -> Option<Token<'_>> {
    let (marker, kind) = match rest.chars().next()? {
        ITALIC_MARKER => (ITALIC_MARKER, TokenKind::Italic),
        CODE_MARKER => (CODE_MARKER, TokenKind::Code),
        _ => return None,
    };
    let content = &rest[marker.len_utf8()..];
    if !content.starts_with(|c: char| !c.is_whitespace() && c != marker) {
        return None;
    }
    let length = find_closing_marker(content, marker)
        .map(|position| position + marker.len_utf8())
        .or_else(|| measure_marked_word(content))?;
    Some(token(&rest[..marker.len_utf8() + length], kind))
}

/// Finds the next marker of the line, if it closes: a letter, a digit or an
/// underscore must not follow it, and a space must not precede it.
fn find_closing_marker(content: &str, marker: char) -> Option<usize> {
    let line = content.lines().next()?;
    let position = line.find(marker)?;
    let follows_space = line[..position].ends_with(char::is_whitespace);
    let precedes_word = line[position + marker.len_utf8()..].starts_with(is_word_character);
    (!follows_space && !precedes_word).then_some(position)
}

fn is_word_character(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Measures the word at the start of the content, without the punctuation that
/// follows it.
fn measure_marked_word(content: &str) -> Option<usize> {
    let word = content.split(char::is_whitespace).next()?;
    let closes_nothing = !word.contains('(');
    let is_after = |c: char| AFTER_MARKED_WORD.contains(c) || (c == ')' && closes_nothing);
    let word = word.trim_end_matches(is_after);
    (!word.is_empty()).then_some(word.len())
}

fn tokenize_chunk(chunk: &str) -> Vec<Token<'_>> {
    if chunk.starts_with(char::is_whitespace) {
        return vec![token(chunk, TokenKind::Space)];
    }
    if chunk.starts_with("``") {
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
    PIECE
        .find_iter(chunk)
        .flat_map(|piece| split_closing_quote(piece.as_str(), &chunk[piece.end()..]))
        .map(|text| token(text, classify_piece(text)))
        .collect()
}

/// Splits off the apostrophe that ends a word without eliding it, as in
/// 'mot'.
fn split_closing_quote<'a>(piece: &'a str, rest: &str) -> Vec<&'a str> {
    let word = piece.trim_end_matches(APOSTROPHES);
    let is_whole = word.is_empty() || word == piece;
    if is_whole || rest.starts_with(char::is_alphabetic) || is_elided(piece) {
        return vec![piece];
    }
    vec![word, &piece[word.len()..]]
}

fn is_elided(piece: &str) -> bool {
    let word = normalize_word(piece.trim_end_matches(APOSTROPHES));
    ELIDED_WORDS.contains(&word.as_str())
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

/// Corrects a token into its own text.
#[cfg(test)]
pub fn keep_text(token: Token) -> CorrectedToken {
    CorrectedToken {
        token,
        text: token.text.to_owned(),
        deviation: None,
    }
}

#[cfg(test)]
mod tests {
    use super::TokenKind::{Code, Italic, Mark, Quote, Space, Verbatim, Word};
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
            ("l'`a b`", vec![("l'", Word), ("`a b`", Code)]),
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
    fn tokenize_keeps_every_short_text() {
        const CHARACTERS: [&str; 10] = ["a", "l", "'", "\"", "`", "_", ".", "-", " ", "\n"];
        let mut texts = vec![String::new()];
        for _ in 0..5 {
            texts = texts
                .iter()
                .flat_map(|text| CHARACTERS.map(|character| format!("{text}{character}")))
                .collect();
            for text in &texts {
                let actual: String = tokenize(text).iter().map(|token| token.text).collect();

                assert_eq!(actual, *text);
            }
        }
    }

    #[test]
    fn tokenize_finds_the_marked_texts() {
        let cases = [
            ("_commit", vec![("_commit", Italic)]),
            ("_commit.", vec![("_commit", Italic), (".", Mark)]),
            ("_pull request_", vec![("_pull request_", Italic)]),
            (
                "_a _b_",
                vec![("_a", Italic), (" ", Space), ("_b_", Italic)],
            ),
            ("l'_un", vec![("l'", Word), ("_un", Italic)]),
            ("(_un)", vec![("(", Mark), ("_un", Italic), (")", Mark)]),
            ("_snake_case", vec![("_snake_case", Italic)]),
            ("snake_case", vec![("snake_case", Verbatim)]),
            ("__init__", vec![("__init__", Verbatim)]),
            ("`git add`", vec![("`git add`", Code)]),
            (
                "`a puis `b`",
                vec![
                    ("`a", Code),
                    (" ", Space),
                    ("puis", Word),
                    (" ", Space),
                    ("`b`", Code),
                ],
            ),
            ("`main(),", vec![("`main()", Code), (",", Mark)]),
        ];

        for (text, expected) in cases {
            let actual: Vec<_> = tokenize(text).iter().map(|t| (t.text, t.kind)).collect();

            assert_eq!(actual, expected, "{text}");
        }
    }

    #[test]
    fn tokenize_finds_the_quotes() {
        let quote = "\"a \"b\"";
        let cases = [
            ("\"a b\"", vec![("\"a b\"", Quote)]),
            ("\"a\n\nb\n\"", vec![("\"a\n\nb\n\"", Quote)]),
            (
                "l'\"a\".",
                vec![("l'", Word), ("\"a\"", Quote), (".", Mark)],
            ),
            ("(\"a\")", vec![("(", Mark), ("\"a\"", Quote), (")", Mark)]),
            (
                "\"a `b\" c",
                vec![("\"a `b\"", Quote), (" ", Space), ("c", Word)],
            ),
            (
                "\"a \"b\" c\"",
                vec![(quote, Quote), (" ", Space), ("c", Word), ("\"", Mark)],
            ),
            (
                "\"a b",
                vec![("\"", Mark), ("a", Word), (" ", Space), ("b", Word)],
            ),
            (
                "\" a\"",
                vec![("\"", Mark), (" ", Space), ("a", Word), ("\"", Mark)],
            ),
            ("«a»", vec![("«", Mark), ("a", Word), ("»", Mark)]),
        ];

        for (text, expected) in cases {
            let actual: Vec<_> = tokenize(text).iter().map(|t| (t.text, t.kind)).collect();

            assert_eq!(actual, expected, "{text}");
        }
    }

    #[test]
    fn content_leaves_out_the_markers() {
        for (text, expected) in [
            ("_un", "un"),
            ("_un deux_", "un deux"),
            ("`x`", "x"),
            ("mot", "mot"),
        ] {
            assert_eq!(tokenize(text)[0].content(), expected, "{text}");
        }
    }

    #[test]
    fn tokenize_keeps_the_whole_text() {
        let text = "« Où ? » l’`été`…\n\n```\nlet a = 1;\n```\n\t`seul ` _ 'q' d'";

        let actual: String = tokenize(text).iter().map(|token| token.text).collect();

        assert_eq!(actual, text);
    }
}
