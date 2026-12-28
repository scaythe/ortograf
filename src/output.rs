//! Writes the corrected text in an output format.

use clap::ValueEnum;
use pulldown_cmark::{Parser, html};

use crate::tokens::{Token, TokenKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// Closes the marks of italics and of code.
    Markdown,
    /// Converts the Markdown text into HTML.
    Html,
    /// Removes the marks of italics and of code.
    Text,
}

/// Writes the text of the tokens. `texts` holds the corrected text of each of
/// them.
pub fn write_text(tokens: &[Token], texts: &[String], format: Format) -> String {
    match format {
        Format::Markdown => write_markdown(tokens, texts),
        Format::Html => write_html(tokens, texts),
        Format::Text => write_plain(tokens, texts),
    }
}

fn write_markdown(tokens: &[Token], texts: &[String]) -> String {
    let write = |(token, text): (&Token, &String)| match token.kind {
        TokenKind::Italic => format!("_{}_", token.content()),
        TokenKind::Code => format!("`{}`", token.content()),
        TokenKind::Word | TokenKind::Verbatim | TokenKind::Mark | TokenKind::Space => text.clone(),
    };
    tokens.iter().zip(texts).map(write).collect()
}

fn write_html(tokens: &[Token], texts: &[String]) -> String {
    let mut output = String::new();
    html::push_html(&mut output, Parser::new(&write_markdown(tokens, texts)));
    output
}

fn write_plain(tokens: &[Token], texts: &[String]) -> String {
    let write = |(token, text): (&Token, &String)| match token.kind {
        TokenKind::Italic | TokenKind::Code => token.content().to_owned(),
        TokenKind::Word | TokenKind::Verbatim | TokenKind::Mark | TokenKind::Space => text.clone(),
    };
    tokens.iter().zip(texts).map(write).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::tokenize;

    #[test]
    fn write_text_follows_the_format() {
        let cases = [
            (Format::Markdown, "un _commit_ et `git add`"),
            (
                Format::Html,
                "<p>un <em>commit</em> et <code>git add</code></p>\n",
            ),
            (Format::Text, "un commit et git add"),
        ];

        for (format, expected) in cases {
            let tokens = tokenize("un _commit et `git add`");
            let texts: Vec<_> = tokens.iter().map(|token| token.text.to_owned()).collect();

            let actual = write_text(&tokens, &texts, format);

            assert_eq!(actual, expected, "{format:?}");
        }
    }
}
