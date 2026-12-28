//! Writes the corrected text in an output format.

use clap::ValueEnum;
use pulldown_cmark::{Parser, html};

use crate::tokens::{CorrectedToken, TokenKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// Closes the marks of italics and of code.
    Markdown,
    /// Converts the Markdown text into HTML.
    Html,
    /// Removes the marks of italics and of code.
    Text,
}

pub fn write_text(corrected: &[CorrectedToken], format: Format) -> String {
    match format {
        Format::Markdown => write_markdown(corrected),
        Format::Html => write_html(corrected),
        Format::Text => write_plain(corrected),
    }
}

fn write_markdown(corrected: &[CorrectedToken]) -> String {
    let write = |CorrectedToken { token, text }: &CorrectedToken| match token.kind {
        TokenKind::Italic => format!("_{}_", token.content()),
        TokenKind::Code => format!("`{}`", token.content()),
        TokenKind::Word
        | TokenKind::Verbatim
        | TokenKind::Quote
        | TokenKind::Mark
        | TokenKind::Space => text.clone(),
    };
    corrected.iter().map(write).collect()
}

fn write_html(corrected: &[CorrectedToken]) -> String {
    let mut output = String::new();
    html::push_html(&mut output, Parser::new(&write_markdown(corrected)));
    output
}

fn write_plain(corrected: &[CorrectedToken]) -> String {
    let write = |CorrectedToken { token, text }: &CorrectedToken| match token.kind {
        TokenKind::Italic | TokenKind::Code => token.content().to_owned(),
        TokenKind::Word
        | TokenKind::Verbatim
        | TokenKind::Quote
        | TokenKind::Mark
        | TokenKind::Space => text.clone(),
    };
    corrected.iter().map(write).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::{keep_text, tokenize};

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
            let corrected: Vec<_> = tokenize("un _commit et `git add`")
                .into_iter()
                .map(keep_text)
                .collect();

            let actual = write_text(&corrected, format);

            assert_eq!(actual, expected, "{format:?}");
        }
    }
}
