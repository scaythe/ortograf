//! Downloads the public data that the model is built from.

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use anyhow::{Context, Result, bail, ensure};
use bzip2::read::MultiBzDecoder;
use regex::{Captures, Regex};
use tempfile::TempDir;

use crate::categories::Category;
use crate::documentation::{convert_asciidoc, extract_sentences};
use crate::graphemes::{Grapheme, split_graphemes};
use crate::model::{EnglishWord, Lexicon, LexiconWord, ModelSources};
use crate::pronunciation::Pronunciation;
use crate::verb_forms::{Mood, VerbForm};

const LEXICON_URL: &str = "https://www.lexique.org/databases/Lexique383/Lexique383.tsv";
const WORD_COLUMN: &str = "ortho";
const LEMMA_COLUMN: &str = "lemme";
const PHONEMES_COLUMN: &str = "phon";
const PART_OF_SPEECH_COLUMN: &str = "cgram";
/// The parts of speech whose lemma is an infinitive.
const VERB_PARTS_OF_SPEECH: [&str; 2] = ["VER", "AUX"];
const GENDER_COLUMN: &str = "genre";
const NUMBER_COLUMN: &str = "nombre";
const VERB_FORMS_COLUMN: &str = "infover";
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

/// The technical documentation in French.
const DOCUMENTATIONS: [Documentation; 3] = [
    Documentation {
        repository: "https://github.com/mdn/translated-content",
        commit: "9c400d84f38c27f038095a23c8acc3c845d0958c",
        directory: "files/fr",
        markup: Markup::Markdown,
    },
    Documentation {
        repository: "https://github.com/kubernetes/website",
        commit: "5867f9a2f58e5d4652b239980d66e1a9b2bf7468",
        directory: "content/fr",
        markup: Markup::Markdown,
    },
    Documentation {
        repository: "https://github.com/progit/progit2-fr",
        commit: "cc9be1ce5a6d52a6652fcf835be315377e2adabc",
        directory: "book",
        markup: Markup::AsciiDoc,
    },
];

/// A directory of a Git repository that holds texts in French.
struct Documentation {
    repository: &'static str,
    commit: &'static str,
    directory: &'static str,
    markup: Markup,
}

#[derive(Clone, Copy)]
enum Markup {
    Markdown,
    AsciiDoc,
}

/// The words of the English subtitles of films, with their count.
const ENGLISH_WORDS_URL: &str = "https://raw.githubusercontent.com/hermitdave/FrequencyWords/\
     525f9b560de45753a5ea01069454e72e9aa541c6/content/2018/en/en_full.txt";

/// Downloads all that a model is built from.
pub fn fetch_model_sources() -> Result<ModelSources> {
    check_git()?;
    Ok(ModelSources {
        lexicon: fetch_lexicon()?,
        graphemes: fetch_graphemes()?,
        sentences: [fetch_sentences()?, fetch_documentation_sentences()?].concat(),
        english_words: fetch_english_words()?,
    })
}

/// Checks that Git is there before the long downloads.
fn check_git() -> Result<()> {
    let is_installed = Command::new("git").arg("--version").output().is_ok();
    ensure!(is_installed, "Git is missing: install it, then try again");
    Ok(())
}

/// Downloads the words of Lexique, with their frequency and their
/// pronunciations.
fn fetch_lexicon() -> Result<Lexicon> {
    parse_lexicon(BufReader::new(download(LEXICON_URL)?))
}

/// Downloads the graphemes of the words of Lexique.
fn fetch_graphemes() -> Result<Vec<Vec<Grapheme>>> {
    parse_graphemes(BufReader::new(download(GRAPHEMES_URL)?))
}

/// Downloads the French sentences of Tatoeba.
fn fetch_sentences() -> Result<Vec<String>> {
    parse_sentences(BufReader::new(MultiBzDecoder::new(download(
        SENTENCES_URL,
    )?)))
}

/// Downloads the sentences of the technical documentation, with Git.
fn fetch_documentation_sentences() -> Result<Vec<String>> {
    let mut sentences = Vec::new();
    for documentation in &DOCUMENTATIONS {
        sentences.extend(fetch_documentation(documentation)?);
    }
    Ok(sentences)
}

fn fetch_documentation(documentation: &Documentation) -> Result<Vec<String>> {
    let clone = TempDir::new()?;
    clone_directory(documentation, clone.path())?;
    read_documentation(documentation, clone.path())
}

/// Clones the directory of a documentation, without the rest of the repository
/// nor its history.
fn clone_directory(documentation: &Documentation, clone: &Path) -> Result<()> {
    let Documentation {
        repository,
        commit,
        directory,
        ..
    } = documentation;
    run_git(clone, &["init", "--quiet"])?;
    run_git(clone, &["remote", "add", "origin", repository])?;
    run_git(clone, &["sparse-checkout", "set", directory])?;
    run_git(
        clone,
        &[
            "fetch",
            "--quiet",
            "--depth=1",
            "--filter=blob:none",
            "origin",
            commit,
        ],
    )?;
    run_git(clone, &["checkout", "--quiet", "FETCH_HEAD"])
}

fn run_git(directory: &Path, arguments: &[&str]) -> Result<()> {
    let status = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(arguments)
        .status()
        .context("cannot run git")?;
    ensure!(status.success(), "git {} failed", arguments.join(" "));
    Ok(())
}

fn read_documentation(documentation: &Documentation, clone: &Path) -> Result<Vec<String>> {
    let mut sentences = Vec::new();
    let extension = documentation.markup.extension();
    for path in list_files(&clone.join(documentation.directory), extension)? {
        sentences.extend(read_sentences(&path, documentation.markup)?);
    }
    Ok(sentences)
}

fn read_sentences(path: &Path, markup: Markup) -> Result<Vec<String>> {
    let content = fs::read_to_string(path)?;
    Ok(match markup {
        Markup::Markdown => extract_sentences(&content),
        Markup::AsciiDoc => extract_sentences(&convert_asciidoc(&content)),
    })
}

impl Markup {
    fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::AsciiDoc => "asc",
        }
    }
}

/// Lists the files of a directory and of its subdirectories that have this
/// extension, in a stable order.
fn list_files(directory: &Path, extension: &str) -> Result<Vec<PathBuf>> {
    let entries = fs::read_dir(directory)?.map(|entry| Ok(entry?.path()));
    let mut paths = entries.collect::<Result<Vec<_>>>()?;
    paths.sort();
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            files.extend(list_files(&path, extension)?);
        } else if path.extension().is_some_and(|found| found == extension) {
            files.push(path);
        }
    }
    Ok(files)
}

/// Downloads the English words of FrequencyWords.
fn fetch_english_words() -> Result<Vec<EnglishWord>> {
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
        word.verb_forms.extend(described.verb_forms);
        for (category, frequency) in described.categories {
            *word.categories.entry(category).or_default() += frequency;
        }
    }
    Ok(lexicon)
}

/// The positions of the columns of the lexicon.
struct LexiconColumns {
    word: usize,
    lemma: usize,
    phonemes: usize,
    part_of_speech: usize,
    gender: usize,
    number: usize,
    verb_forms: usize,
    films_frequency: usize,
    books_frequency: usize,
}

impl LexiconColumns {
    fn find(header: &str) -> Result<Self> {
        Ok(Self {
            word: find_column(header, WORD_COLUMN)?,
            lemma: find_column(header, LEMMA_COLUMN)?,
            phonemes: find_column(header, PHONEMES_COLUMN)?,
            part_of_speech: find_column(header, PART_OF_SPEECH_COLUMN)?,
            gender: find_column(header, GENDER_COLUMN)?,
            number: find_column(header, NUMBER_COLUMN)?,
            verb_forms: find_column(header, VERB_FORMS_COLUMN)?,
            films_frequency: find_column(header, FILMS_FREQUENCY_COLUMN)?,
            books_frequency: find_column(header, BOOKS_FREQUENCY_COLUMN)?,
        })
    }

    /// Returns the word of a line, with its pronunciation, its category, its
    /// forms as a verb, and its frequency in films and in books together.
    fn read_line(&self, line: &str) -> Result<(String, LexiconWord)> {
        let films_frequency: f64 = read_field(line, self.films_frequency)?.parse()?;
        let books_frequency: f64 = read_field(line, self.books_frequency)?.parse()?;
        let phonemes = read_field(line, self.phonemes)?;
        let frequency = films_frequency + books_frequency;
        let word = LexiconWord {
            frequency,
            pronunciations: [Pronunciation::from_lexique(phonemes)].into(),
            categories: [(self.read_category(line)?, frequency)].into(),
            verb_forms: self.read_verb_forms(line)?,
        };
        Ok((join_ligature(read_field(line, self.word)?), word))
    }

    fn read_verb_forms(&self, line: &str) -> Result<BTreeSet<VerbForm>> {
        if !VERB_PARTS_OF_SPEECH.contains(&read_field(line, self.part_of_speech)?) {
            return Ok(BTreeSet::new());
        }
        let infinitive = join_ligature(read_field(line, self.lemma)?);
        let phonemes = read_field(line, self.phonemes)?;
        let forms = read_field(line, self.verb_forms)?.split(';');
        Ok(forms
            .filter(|form| !form.is_empty())
            .map(|form| VerbForm {
                infinitive: infinitive.clone(),
                mood: Mood::from_lexique(form),
                phonemes: phonemes.to_owned(),
            })
            .collect())
    }

    fn read_category(&self, line: &str) -> Result<Category> {
        Ok(Category::from_lexique(
            read_field(line, self.part_of_speech)?,
            read_field(line, self.gender)?,
            read_field(line, self.number)?,
            read_field(line, self.verb_forms)?,
        ))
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
        let content = "ortho\tphon\tlemme\tcgram\tgenre\tnombre\tfreqfilms2\tfreqlivres\tinfover\n\
             plus\tply\tplus\tADV\t\t\t1\t2\t\n\
             plus\tplys\tplus\tNOM\tm\ts\t3\t4.5\t\n\
             plus\tplys\tplus\tADV\t\t\t1\t0\t\n\
             plus\tply\tplaire\tVER\t\t\t0\t0.5\tind:pas:1s;\n";

        let actual = parse_lexicon(content.as_bytes()).unwrap();

        let expected = LexiconWord {
            frequency: 12.0,
            pronunciations: ["ply", "plys"].map(Pronunciation::from_lexique).into(),
            categories: [
                (Category::from_lexique("ADV", "", "", ""), 4.0),
                (Category::from_lexique("NOM", "m", "s", ""), 7.5),
                (Category::from_lexique("VER", "", "", "ind:pas:1s;"), 0.5),
            ]
            .into(),
            verb_forms: [VerbForm {
                infinitive: "plaire".to_owned(),
                mood: Mood::Conjugated,
                phonemes: "ply".to_owned(),
            }]
            .into(),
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
