//! Extracts the sentences of technical documentation.

use std::sync::LazyLock;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use regex::Regex;

/// A macro of MDN with a text, such as `{{HTMLElement("a")}}`. It often writes
/// code.
static MACRO_WITH_TEXT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\{\{\s*\w+\(\s*["']([^"'`]*)["'][^{}]*\}\}"#).unwrap());
/// Another macro of MDN or of Kubernetes, such as `{{< note >}}`.
static MACRO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{[^{}]*\}\}").unwrap());

/// A line of AsciiDoc that only bounds a block of code.
static CODE_BOUND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:-{4,}|\.{4,})$").unwrap());
/// A line of AsciiDoc that is not a part of a paragraph: a title, the bound of
/// another block, its attributes or a directive.
static MARKUP_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:=+(?: .*)?|\[.*\]|\.\w.*|\w+::.*|//.*)$").unwrap());
/// An entry of the index, a reference or a footnote of AsciiDoc.
static HIDDEN_TEXT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\(\(\(.*?\)\)\)|<<.*?>>|footnote:\[.*?\]").unwrap());
static ASCIIDOC_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:https?|link):[^\s\[]+\[(.*?)\]").unwrap());

/// Returns the paragraphs of a text in Markdown that are made of sentences.
/// Their code stays between backquotes.
pub fn extract_sentences(markdown: &str) -> Vec<String> {
    let markdown = MACRO_WITH_TEXT.replace_all(markdown, "`$1`");
    let markdown = MACRO.replace_all(&markdown, "");
    let mut paragraphs = list_paragraphs(&markdown);
    paragraphs.retain(|paragraph| paragraph.ends_with(['.', '!', '?', ':']));
    paragraphs
}

/// Lists the texts of the paragraphs and of the list items, on one line each.
fn list_paragraphs(markdown: &str) -> Vec<String> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut paragraphs = vec![String::new()];
    let mut ignored_blocks = 0;
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Start(tag) if is_ignored(&tag.to_end()) => ignored_blocks += 1,
            Event::End(tag) if is_ignored(&tag) => ignored_blocks -= 1,
            _ if ignored_blocks > 0 => {}
            Event::Start(Tag::Paragraph | Tag::Item) => paragraphs.push(String::new()),
            event => write_event(&event, paragraphs.last_mut().expect("never empty")),
        }
    }
    paragraphs
        .iter()
        .map(|paragraph| clean_paragraph(paragraph))
        .collect()
}

fn is_ignored(tag: &TagEnd) -> bool {
    matches!(
        tag,
        TagEnd::Heading(_)
            | TagEnd::CodeBlock
            | TagEnd::HtmlBlock
            | TagEnd::Table
            | TagEnd::Image
            | TagEnd::MetadataBlock(_)
    )
}

fn write_event(event: &Event, paragraph: &mut String) {
    match event {
        Event::Text(text) => paragraph.push_str(text),
        Event::Code(code) => paragraph.push_str(&format!("`{code}`")),
        Event::SoftBreak | Event::HardBreak => paragraph.push(' '),
        _ => {}
    }
}

/// Writes a paragraph on one line, without the colon that starts a description of
/// MDN.
fn clean_paragraph(paragraph: &str) -> String {
    let words: Vec<&str> = paragraph.split_whitespace().collect();
    words.join(" ").trim_start_matches(": ").to_owned()
}

/// Writes in Markdown the paragraphs and the blocks of code of a text in
/// AsciiDoc. The titles are lost.
pub fn convert_asciidoc(asciidoc: &str) -> String {
    asciidoc
        .lines()
        .map(|line| convert_asciidoc_line(line) + "\n")
        .collect()
}

fn convert_asciidoc_line(line: &str) -> String {
    if CODE_BOUND.is_match(line) {
        return "```".to_owned();
    }
    if MARKUP_LINE.is_match(line) {
        return String::new();
    }
    let line = HIDDEN_TEXT.replace_all(line, "");
    ASCIIDOC_LINK.replace_all(&line, "$1").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_sentences_only_keeps_the_sentences() {
        let markdown = "\
---
title: Le titre.
---

# Un titre.

Un *lien* vers [la
page](/fr/page).

```js
Du code.
```

| Un tableau. |
| ----------- |
| Une case.   |

- Un élément.
- `attribut`
  - : Une description avec `du code` et {{HTMLElement(\"a\")}}.

{{< note >}}
Une note&nbsp;!
{{< /note >}}

Un fragment
";

        let actual = extract_sentences(markdown);

        let expected = [
            "Un lien vers la page.",
            "Un élément.",
            "Une description avec `du code` et `a`.",
            "Une note !",
        ];
        assert_eq!(actual, expected);
    }

    #[test]
    fn convert_asciidoc_only_keeps_the_text_and_the_code() {
        let asciidoc = "\
[[s_undoing]]
=== Un titre

Une _phrase_.(((index, phrase)))
Un https://git-scm.com[lien].

[source,console]
----
$ git commit
----

[NOTE]
====
Une note.
====

.Une légende.
image::images/lifecycle.png[Une image.]
";

        let actual = extract_sentences(&convert_asciidoc(asciidoc));

        assert_eq!(actual, ["Une phrase. Un lien.", "Une note."]);
    }
}
