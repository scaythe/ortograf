//! Downloads the public data that the model is built from.

use std::io::{BufRead, BufReader, Read};
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use bzip2::read::MultiBzDecoder;
use regex::{Captures, Regex};

use crate::graphemes::Grapheme;
use crate::model::{EnglishWord, Lexicon, LexiconWord};
use crate::pronunciation::Pronunciation;

const LEXICON_URL: &str = "https://www.lexique.org/databases/Lexique383/Lexique383.tsv";
const WORD_COLUMN: &str = "ortho";
const PHONEMES_COLUMN: &str = "phon";
/// Occurrences per million words of film subtitles.
const FILMS_FREQUENCY_COLUMN: &str = "freqfilms2";
/// Occurrences per million words of books.
const BOOKS_FREQUENCY_COLUMN: &str = "freqlivres";

/// The "oe" that stands for "œ" in Lexique, which never holds this letter. The
/// other ones, as in "moelle" and "coexister", are two letters.
static SPLIT_LIGATURE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[-' ])oe|oe(?:u|il|d)|foet|coel").unwrap());

/// The words of Lexique, split into graphemes by Lexique-Infra.
const GRAPHEMES_URL: &str = "http://www.lexique.org/databases/Lexique-Infra/\
     Lexique-Infra%201.00/Lexique.Infra.Corresp.Graph%C3%A8me.Phon%C3%A8me.tsv";
const GRAPHEMES_COLUMN: &str = "assoc";

const SENTENCES_URL: &str =
    "https://downloads.tatoeba.org/exports/per_language/fra/fra_sentences.tsv.bz2";

/// The words of the English subtitles of films, with their count.
const ENGLISH_WORDS_URL: &str = "https://raw.githubusercontent.com/hermitdave/FrequencyWords/\
     525f9b560de45753a5ea01069454e72e9aa541c6/content/2018/en/en_full.txt";

/// Downloads the words of Lexique, with their frequency and their
/// pronunciations.
pub fn fetch_lexicon() -> Result<Lexicon> {
    parse_lexicon(BufReader::new(download(LEXICON_URL)?))
}

/// Downloads the graphemes of the words of Lexique.
pub fn fetch_graphemes() -> Result<Vec<Vec<Grapheme>>> {
    parse_graphemes(BufReader::new(download(GRAPHEMES_URL)?))
}

/// Downloads the French sentences of Tatoeba.
pub fn fetch_sentences() -> Result<Vec<String>> {
    parse_sentences(BufReader::new(MultiBzDecoder::new(download(
        SENTENCES_URL,
    )?)))
}

/// Downloads the English words of FrequencyWords.
pub fn fetch_english_words() -> Result<Vec<EnglishWord>> {
    parse_english_words(BufReader::new(download(ENGLISH_WORDS_URL)?))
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

    let mut lexicon = Lexicon::new();
    for line in content.lines() {
        let (text, described) = columns.read_line(&line?)?;
        // A word has one line for each of its parts of speech.
        let word = lexicon.entry(text).or_default();
        word.frequency += described.frequency;
        word.pronunciations.extend(described.pronunciations);
    }
    Ok(lexicon)
}

/// The positions of the columns of the lexicon.
struct LexiconColumns {
    word: usize,
    phonemes: usize,
    films_frequency: usize,
    books_frequency: usize,
}

impl LexiconColumns {
    fn find(header: &str) -> Result<Self> {
        Ok(Self {
            word: find_column(header, WORD_COLUMN)?,
            phonemes: find_column(header, PHONEMES_COLUMN)?,
            films_frequency: find_column(header, FILMS_FREQUENCY_COLUMN)?,
            books_frequency: find_column(header, BOOKS_FREQUENCY_COLUMN)?,
        })
    }

    /// Returns the word of a line, with its pronunciation, and its frequency in
    /// films and in books together.
    fn read_line(&self, line: &str) -> Result<(String, LexiconWord)> {
        let films_frequency: f64 = read_field(line, self.films_frequency)?.parse()?;
        let books_frequency: f64 = read_field(line, self.books_frequency)?.parse()?;
        let phonemes = read_field(line, self.phonemes)?;
        let word = LexiconWord {
            frequency: films_frequency + books_frequency,
            pronunciations: [Pronunciation::from_lexique(phonemes)].into(),
        };
        Ok((join_ligature(read_field(line, self.word)?), word))
    }
}

/// Writes the "œ" of a word of Lexique.
fn join_ligature(word: &str) -> String {
    SPLIT_LIGATURE
        .replace_all(word, |found: &Captures| found[0].replace("oe", "œ"))
        .into_owned()
}

fn parse_graphemes(mut content: impl BufRead) -> Result<Vec<Vec<Grapheme>>> {
    let mut header = String::new();
    content.read_line(&mut header)?;
    let column = find_column(&header, GRAPHEMES_COLUMN)?;

    let mut words = Vec::new();
    for line in content.lines() {
        let line = line?;
        let association = read_field(&line, column)?;
        // The full stop of "tél." looks like the separator of the graphemes.
        if !association.contains("..") {
            words.push(split_graphemes(association)?);
        }
    }
    Ok(words)
}

/// Reads the graphemes of a word with their sounds, such as "ch-S.â-a.t-t.eau-o".
pub(crate) fn split_graphemes(association: &str) -> Result<Vec<Grapheme>> {
    let read = |grapheme: &str| {
        let parts = grapheme.rsplit_once('-');
        let (letters, phonemes) =
            parts.with_context(|| format!("unknown grapheme in {association}"))?;
        Ok(Grapheme::from_lexique(letters, phonemes))
    };
    association
        .trim_end_matches('.')
        .split('.')
        .map(read)
        .collect()
}

/// Returns the position of a column in a table separated by tabs.
fn find_column(header: &str, name: &str) -> Result<usize> {
    let position = header
        .trim_end()
        .split('\t')
        .position(|column| column == name);
    position.with_context(|| format!("the data lacks the column {name}"))
}

fn read_field(line: &str, column: usize) -> Result<&str> {
    let field = line.split('\t').nth(column);
    field.with_context(|| format!("incomplete line in the data: {line}"))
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

/// Reads lines made of a word and its count, separated by a space.
fn parse_english_words(content: impl BufRead) -> Result<Vec<EnglishWord>> {
    let read = |line: std::io::Result<String>| {
        let line = line?;
        let parts = line.split_once(' ');
        let (text, count) =
            parts.with_context(|| format!("incomplete line in the English words: {line}"))?;
        Ok(EnglishWord {
            text: text.to_owned(),
            count: count.parse()?,
        })
    };
    content.lines().map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lexicon_joins_the_lines_of_a_word() {
        let content = "ortho\tphon\tfreqfilms2\tfreqlivres\nplus\tply\t1\t2\nplus\tplys\t3\t4.5\n";

        let actual = parse_lexicon(content.as_bytes()).unwrap();

        let expected = LexiconWord {
            frequency: 10.5,
            pronunciations: ["ply", "plys"].map(Pronunciation::from_lexique).into(),
        };
        assert_eq!(actual, Lexicon::from([("plus".to_owned(), expected)]));
    }

    #[test]
    fn parse_lexicon_rejects_a_file_without_the_expected_columns() {
        assert!(parse_lexicon("word\tfrequency\n".as_bytes()).is_err());
    }

    #[test]
    fn join_ligature_only_joins_the_letters_of_a_ligature() {
        for (word, expected) in [
            ("coeur", "cœur"),
            ("manoeuvre", "manœuvre"),
            ("trompe-l'oeil", "trompe-l'œil"),
            ("oeil-de-boeuf", "œil-de-bœuf"),
            ("oesophage", "œsophage"),
            ("foetus", "fœtus"),
            ("coeliaque", "cœliaque"),
            ("myxoedémateuse", "myxœdémateuse"),
            ("coexister", "coexister"),
            ("coefficient", "coefficient"),
            ("moelle", "moelle"),
            ("poète", "poète"),
        ] {
            assert_eq!(join_ligature(word), expected);
        }
    }

    #[test]
    fn parse_graphemes_reads_the_letters_and_the_sounds() {
        let content = "item\tassoc\nchâteaux\tch-S.â-a.t-t.eau-o.x-#\ntél.\tt-t.é-e.l-l..-#\n";

        let actual = parse_graphemes(content.as_bytes()).unwrap();

        let expected = [("ch", "S"), ("a", "a"), ("t", "t"), ("eau", "o"), ("x", "")];
        let expected = expected.map(|(letters, sounds)| Grapheme {
            letters: letters.to_owned(),
            sounds: sounds.to_owned(),
        });
        assert_eq!(actual, [expected]);
    }

    #[test]
    fn parse_graphemes_rejects_a_grapheme_without_sounds() {
        assert!(parse_graphemes("assoc\na-a.b\n".as_bytes()).is_err());
    }

    #[test]
    fn parse_sentences_reads_the_third_column() {
        let actual = parse_sentences("1\tfra\tBonjour.\n".as_bytes()).unwrap();

        assert_eq!(actual, ["Bonjour."]);
    }

    #[test]
    fn parse_english_words_reads_the_counts() {
        let actual = parse_english_words("you 12\nlayer 3\n".as_bytes()).unwrap();

        let expected = [("you", 12), ("layer", 3)].map(|(text, count)| EnglishWord {
            text: text.to_owned(),
            count,
        });
        assert_eq!(actual, expected);
    }

    #[test]
    fn parse_english_words_rejects_a_word_without_a_count() {
        assert!(parse_english_words("you\n".as_bytes()).is_err());
    }
}
