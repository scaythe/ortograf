//! Downloads the public data that the model is built from.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};

use anyhow::{Context, Result, bail};
use bzip2::read::MultiBzDecoder;

use crate::model::Lexicon;

const LEXICON_URL: &str = "https://www.lexique.org/databases/Lexique383/Lexique383.tsv";
const WORD_COLUMN: &str = "ortho";
/// Occurrences per million words of film subtitles.
const FILMS_FREQUENCY_COLUMN: &str = "freqfilms2";
/// Occurrences per million words of books.
const BOOKS_FREQUENCY_COLUMN: &str = "freqlivres";

const SENTENCES_URL: &str =
    "https://downloads.tatoeba.org/exports/per_language/fra/fra_sentences.tsv.bz2";

/// Downloads the words of Lexique, with their frequency.
pub fn fetch_lexicon() -> Result<Lexicon> {
    parse_lexicon(BufReader::new(download(LEXICON_URL)?))
}

/// Downloads the French sentences of Tatoeba.
pub fn fetch_sentences() -> Result<Vec<String>> {
    parse_sentences(BufReader::new(MultiBzDecoder::new(download(
        SENTENCES_URL,
    )?)))
}

fn download(url: &str) -> Result<impl Read + use<>> {
    let response = ureq::get(url)
        .call()
        .with_context(|| format!("cannot download {url}"))?;
    Ok(response.into_body().into_reader())
}

fn parse_lexicon(mut content: impl BufRead) -> Result<Lexicon> {
    let mut header = String::new();
    content.read_line(&mut header)?;
    let columns = LexiconColumns::find(&header)?;

    let mut lexicon: Lexicon = HashMap::new();
    for line in content.lines() {
        let (word, frequency) = columns.read_line(&line?)?;
        // A word has one line for each of its parts of speech.
        *lexicon.entry(word).or_default() += frequency;
    }
    Ok(lexicon)
}

/// The positions of the columns of the lexicon.
struct LexiconColumns {
    word: usize,
    films_frequency: usize,
    books_frequency: usize,
}

impl LexiconColumns {
    fn find(header: &str) -> Result<Self> {
        let columns: Vec<&str> = header.trim_end().split('\t').collect();
        let find_column = |name: &str| {
            let position = columns.iter().position(|column| *column == name);
            position.with_context(|| format!("the lexicon lacks the column {name}"))
        };
        Ok(Self {
            word: find_column(WORD_COLUMN)?,
            films_frequency: find_column(FILMS_FREQUENCY_COLUMN)?,
            books_frequency: find_column(BOOKS_FREQUENCY_COLUMN)?,
        })
    }

    /// Returns the word of a line, and its frequency in films and in books
    /// together.
    fn read_line(&self, line: &str) -> Result<(String, f64)> {
        let fields: Vec<&str> = line.split('\t').collect();
        let read_field = |column: usize| {
            let field = fields.get(column).copied();
            field.with_context(|| format!("incomplete line in the lexicon: {line}"))
        };
        let films_frequency: f64 = read_field(self.films_frequency)?.parse()?;
        let books_frequency: f64 = read_field(self.books_frequency)?.parse()?;
        let word = read_field(self.word)?.to_owned();
        Ok((word, films_frequency + books_frequency))
    }
}

/// Reads lines made of an identifier, a language and a sentence.
fn parse_sentences(content: impl BufRead) -> Result<Vec<String>> {
    let mut sentences = Vec::new();
    for line in content.lines() {
        let line = line?;
        let Some(sentence) = line.splitn(3, '\t').nth(2) else {
            bail!("incomplete line in the sentences: {line}");
        };
        sentences.push(sentence.to_owned());
    }
    Ok(sentences)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lexicon_adds_the_frequencies_of_a_word() {
        let content = "ortho\tphon\tfreqfilms2\tfreqlivres\na\ta\t1\t2\na\ta\t3\t4.5\n";

        let actual = parse_lexicon(content.as_bytes()).unwrap();

        assert_eq!(actual, HashMap::from([("a".to_owned(), 10.5)]));
    }

    #[test]
    fn parse_lexicon_rejects_a_file_without_the_expected_columns() {
        assert!(parse_lexicon("word\tfrequency\n".as_bytes()).is_err());
    }

    #[test]
    fn parse_sentences_reads_the_third_column() {
        let actual = parse_sentences("1\tfra\tBonjour.\n".as_bytes()).unwrap();

        assert_eq!(actual, ["Bonjour."]);
    }
}
