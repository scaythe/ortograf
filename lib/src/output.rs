//! Writes the corrected text in an output format.

use pulldown_cmark::{Parser, html};

use crate::tokens::{CorrectedToken, TokenKind};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Closes the marks of italics and of code.
    #[default]
    Markdown,
    /// Converts the Markdown text into HTML.
    Html,
    /// Removes the marks of italics and of code.
    Text,
}

impl Format {
    pub const ALL: [Self; 3] = [Self::Markdown, Self::Html, Self::Text];

    /// Returns the name that the user sees.
    pub fn name(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown",
            Self::Html => "HTML",
            Self::Text => "Plain text",
        }
    }

    /// Returns the format after this one, and the first one after the last one.
    pub fn next(self) -> Self {
        match self {
            Self::Markdown => Self::Html,
            Self::Html => Self::Text,
            Self::Text => Self::Markdown,
        }
    }
}

pub fn write_text(corrected: &[CorrectedToken], format: Format) -> String {
    match format {
        Format::Markdown => write_markdown(corrected),
        Format::Html => write_html(corrected),
        Format::Text => write_plain(corrected),
    }
}

fn write_markdown(corrected: &[CorrectedToken]) -> String {
    let write = |CorrectedToken { token, text, .. }: &CorrectedToken| match token.kind {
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
    let write = |CorrectedToken { token, text, .. }: &CorrectedToken| match token.kind {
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
