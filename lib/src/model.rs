//! The model: a database that holds the dictionary and the statistics.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, Statement, params};

use crate::categories::{Category, CategoryId, find_main_category};
use crate::counts::{CountedEntry, EntryKind, SequenceCounts, count_sequences};
use crate::dictionary::Dictionary;
use crate::graphemes::{Grapheme, compute_probabilities};
use crate::misspellings::find_correct_sentences;
use crate::pronouncer::{GraphemeId, Pronouncer, write_context};
use crate::pronunciation::Pronunciation;
use crate::simplify::SimplifiedForm;
use crate::statistics::{EntryId, Statistics};
use crate::tokens::{HYPHEN, tokenize};
use crate::verb_forms::{VerbForm, find_homophones};

/// A word of the sentences that the lexicon lacks is known from this count on.
/// Rarer ones are often misspelled.
const MIN_COUNT_OUTSIDE_LEXICON: u32 = 3;
/// A compound that the lexicon lacks is known from this count on.
const MIN_COMPOUND_COUNT: u32 = 3;
/// Weight of the sentences in the probability of a word, against the lexicon.
const SENTENCES_WEIGHT: f64 = 0.7;
/// Probability of a known word that is absent from the sentences and that the
/// lexicon never met.
const MIN_WORD_PROBABILITY: f64 = 1e-9;
/// An English word is known from this count on. Rarer ones are often misspelled,
/// or words of other languages.
const MIN_ENGLISH_COUNT: u64 = 100;

/// The French letters that ASCII lacks.
const FRENCH_LETTERS: &str = "àâæçéèêëîïôœùûüÿ";

/// Changes with the tables, so that a program does not read the model of another
/// version.
const MODEL_VERSION: i32 = 4;
const SCHEMA: &str = "
    CREATE TABLE entries (
        id INTEGER PRIMARY KEY,
        text TEXT NOT NULL UNIQUE,
        -- NULL for the entries that are not words, such as punctuation.
        form TEXT,
        count INTEGER NOT NULL,
        probability REAL NOT NULL,
        is_name INTEGER NOT NULL,
        -- NULL for the entries that the lexicon lacks.
        category INTEGER,
        -- The number of different words after the entry.
        following_words INTEGER NOT NULL DEFAULT 0,
        -- The number of different pairs of a word before the entry and one after.
        surrounding_pairs INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE categories (id INTEGER PRIMARY KEY, probability REAL NOT NULL);
    -- The compounds, by the simplified form of their words written together.
    CREATE TABLE compounds (form TEXT, text TEXT, PRIMARY KEY (form, text)) WITHOUT ROWID;
    CREATE TABLE expressions (
        form TEXT, text TEXT, frequency REAL NOT NULL, PRIMARY KEY (form, text)
    ) WITHOUT ROWID;
    CREATE TABLE pronunciations (
        pronunciation TEXT, text TEXT, PRIMARY KEY (pronunciation, text)
    ) WITHOUT ROWID;
    CREATE TABLE verb_forms (
        text TEXT, infinitive TEXT, PRIMARY KEY (text, infinitive)
    ) WITHOUT ROWID;
    CREATE TABLE verb_homophones (
        text TEXT, other TEXT, PRIMARY KEY (text, other)
    ) WITHOUT ROWID;
    CREATE TABLE english_words (
        text TEXT PRIMARY KEY, probability REAL NOT NULL
    ) WITHOUT ROWID;
    CREATE TABLE graphemes (id INTEGER PRIMARY KEY, letters TEXT, sounds TEXT);
    -- The context holds the identifiers of the graphemes before this one, if any.
    CREATE TABLE grapheme_sequences (
        context TEXT, grapheme INTEGER, probability REAL NOT NULL,
        PRIMARY KEY (context, grapheme)
    ) WITHOUT ROWID;
    CREATE TABLE pairs (
        first INTEGER, second INTEGER,
        -- The number of different words before the pair.
        preceding_words INTEGER NOT NULL,
        -- How many times a word follows the pair, and the number of different ones.
        following_count INTEGER NOT NULL, following_words INTEGER NOT NULL,
        PRIMARY KEY (first, second)
    ) WITHOUT ROWID;
    -- How many times a word of a category follows an entry.
    CREATE TABLE category_pairs (
        first INTEGER, category INTEGER, count INTEGER NOT NULL,
        PRIMARY KEY (first, category)
    ) WITHOUT ROWID;
    CREATE TABLE triples (
        first INTEGER, second INTEGER, third INTEGER, count INTEGER NOT NULL,
        PRIMARY KEY (first, second, third)
    ) WITHOUT ROWID;
";
const INDEXES: &str = "
    CREATE INDEX entries_form ON entries (form);
    CREATE INDEX graphemes_letters ON graphemes (letters);
";

pub struct Model {
    connection: Connection,
}

impl Model {
    pub fn open(path: &Path) -> Result<Self> {
        if !path.exists() {
            bail!(
                "no model in {}: run \"ortograf build\" first",
                path.display()
            );
        }
        let connection = open_read_only(path)?;
        ensure!(
            read_version(&connection)? == MODEL_VERSION,
            "the model {} comes from another version of ortograf: run \"ortograf build\" again",
            path.display()
        );
        // Without a transaction, SQLite would lock the file at each query, which
        // takes most of the time of a correction.
        connection.execute_batch("BEGIN")?;
        Ok(Self { connection })
    }

    /// Tells whether there is a model that `open` can read.
    pub fn exists(path: &Path) -> Result<bool> {
        Ok(path.exists() && read_version(&open_read_only(path)?)? == MODEL_VERSION)
    }

    pub fn dictionary(&self) -> Dictionary<'_> {
        Dictionary::new(&self.connection)
    }

    pub fn pronouncer(&self) -> Pronouncer<'_> {
        Pronouncer::new(&self.connection)
    }

    pub fn statistics(&self) -> Statistics<'_> {
        Statistics::new(&self.connection)
    }
}

fn open_read_only(path: &Path) -> Result<Connection> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("cannot open the model {}", path.display()))
}

fn read_version(connection: &Connection) -> Result<i32> {
    Ok(connection.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

/// The words of a lexicon. Their order makes the same data always give the same
/// model.
pub type Lexicon = BTreeMap<String, LexiconWord>;

#[derive(Debug, Default, PartialEq)]
pub struct LexiconWord {
    /// In any unit.
    pub frequency: f64,
    pub pronunciations: BTreeSet<Pronunciation>,
    /// The frequency of the word in each of its categories.
    pub categories: BTreeMap<Category, f64>,
    /// What the word can be as a verb.
    pub verb_forms: BTreeSet<VerbForm>,
}

/// An English word with its number of occurrences in a set of texts.
#[derive(Debug, PartialEq, Eq)]
pub struct EnglishWord {
    /// In lowercase.
    pub text: String,
    pub count: u64,
}

/// What a model is built from.
#[derive(Debug, Default)]
pub struct ModelSources {
    /// French sentences. The model leaves out those with a misspelled word.
    pub sentences: Vec<String>,
    pub lexicon: Lexicon,
    /// The graphemes of French words.
    pub graphemes: Vec<Vec<Grapheme>>,
    pub english_words: Vec<EnglishWord>,
}

/// Builds a model in an empty database.
pub fn build_model(mut connection: Connection, sources: &ModelSources) -> Result<Model> {
    let lexicon = &sources.lexicon;
    let mut counts = count_sequences(find_correct_sentences(&sources.sentences, lexicon));
    counts.add_words(lexicon.keys());
    let transaction = connection.transaction()?;
    transaction.execute_batch(SCHEMA)?;
    transaction.pragma_update(None, "user_version", MODEL_VERSION)?;
    insert_entries(&transaction, &counts, lexicon)?;
    insert_categories(&transaction, lexicon)?;
    insert_compounds(&transaction, &counts.compounds, lexicon)?;
    insert_expressions(&transaction, lexicon)?;
    insert_pronunciations(&transaction, lexicon)?;
    insert_verb_forms(&transaction, lexicon)?;
    insert_verb_homophones(&transaction, lexicon)?;
    insert_english_words(&transaction, &sources.english_words)?;
    insert_graphemes(&transaction, &compute_probabilities(&sources.graphemes))?;
    insert_pairs(&transaction, &counts.triples)?;
    update_entry_followers(&transaction)?;
    insert_triples(&transaction, &counts.triples)?;
    insert_category_pairs(&transaction)?;
    transaction.execute_batch(INDEXES)?;
    transaction.commit()?;
    Ok(Model { connection })
}

fn insert_entries(
    connection: &Connection,
    counts: &SequenceCounts,
    lexicon: &Lexicon,
) -> Result<()> {
    let probabilities = EntryProbabilities::new(counts, lexicon);
    let mut insertion = connection.prepare(
        "INSERT INTO entries (id, text, form, count, probability, is_name)
         VALUES (?, ?, ?, ?, ?, ?)",
    )?;
    let misspellings = find_misspellings(lexicon);
    let known = counts.entries.iter().filter(|entry| {
        lexicon.contains_key(&entry.text)
            || is_common(entry) && !is_misspelled(entry, &misspellings)
    });
    for entry in known {
        insert_entry(&mut insertion, entry, probabilities.compute(entry))?;
    }
    Ok(())
}

/// Tells whether an entry that the lexicon lacks is common enough to be known.
fn is_common(entry: &CountedEntry) -> bool {
    entry.kind == EntryKind::Mark || entry.count >= MIN_COUNT_OUTSIDE_LEXICON
}

/// Returns the simplified spellings of the lexicon that are not words of it.
fn find_misspellings(lexicon: &Lexicon) -> HashSet<String> {
    lexicon
        .keys()
        .map(|word| SimplifiedForm::of(word).as_str().to_owned())
        .filter(|form| !lexicon.contains_key(form))
        .collect()
}

/// Tells whether an entry that the lexicon lacks is a misspelled word, such as
/// "etre" for "être" or "á" for "à". The correction would take it for a correct
/// word.
fn is_misspelled(entry: &CountedEntry, misspellings: &HashSet<String>) -> bool {
    entry.kind == EntryKind::Word
        && !entry.is_name()
        && (misspellings.contains(&entry.text) || !entry.text.chars().all(is_french))
}

/// Tells whether a character of a word exists in French.
fn is_french(character: char) -> bool {
    character.is_ascii() || FRENCH_LETTERS.contains(character)
}

fn insert_entry(insertion: &mut Statement, entry: &CountedEntry, probability: f64) -> Result<()> {
    let form = match entry.kind {
        EntryKind::Word => Some(SimplifiedForm::of(&entry.text)),
        EntryKind::Mark => None,
    };
    insertion.execute(params![
        entry.id.0,
        entry.text,
        form.as_ref().map(SimplifiedForm::as_str),
        entry.count,
        probability,
        entry.is_name(),
    ])?;
    Ok(())
}

/// Computes the probability of an entry without its context.
struct EntryProbabilities<'a> {
    lexicon: &'a Lexicon,
    lexicon_total: f64,
    sentences_total: f64,
}

impl<'a> EntryProbabilities<'a> {
    fn new(counts: &SequenceCounts, lexicon: &'a Lexicon) -> Self {
        Self {
            lexicon,
            lexicon_total: lexicon.values().map(|word| word.frequency).sum(),
            sentences_total: counts
                .entries
                .iter()
                .map(|entry| f64::from(entry.count))
                .sum(),
        }
    }

    fn compute(&self, entry: &CountedEntry) -> f64 {
        let in_sentences = f64::from(entry.count) / self.sentences_total;
        let word = self.lexicon.get(&entry.text);
        let frequency = word.map_or(0.0, |word| word.frequency);
        let in_lexicon = frequency / self.lexicon_total;
        SENTENCES_WEIGHT * in_sentences
            + (1.0 - SENTENCES_WEIGHT) * in_lexicon
            + MIN_WORD_PROBABILITY
    }
}

/// Gives their main category to the entries of the lexicon, and inserts the
/// probability of each category.
fn insert_categories(connection: &Connection, lexicon: &Lexicon) -> Result<()> {
    let mut update = connection.prepare("UPDATE entries SET category = ? WHERE text = ?")?;
    let mut ids = BTreeMap::new();
    for (text, word) in lexicon {
        if let Some(category) = find_main_category(&word.categories) {
            let next_id = CategoryId(u32::try_from(ids.len())?);
            let id = *ids.entry(category).or_insert(next_id);
            update.execute(params![id.0, text])?;
        }
    }
    connection.execute(
        "INSERT INTO categories (id, probability)
         SELECT category, sum(probability) FROM entries
         WHERE category IS NOT NULL GROUP BY category",
        [],
    )?;
    Ok(())
}

fn insert_compounds(
    connection: &Connection,
    compounds: &BTreeMap<String, u32>,
    lexicon: &Lexicon,
) -> Result<()> {
    let mut insertion =
        connection.prepare("INSERT OR IGNORE INTO compounds (form, text) VALUES (?, ?)")?;
    let from_sentences = compounds
        .iter()
        .filter(|(_, count)| **count >= MIN_COMPOUND_COUNT)
        .map(|(text, _)| text);
    let from_lexicon = lexicon.keys().filter(|word| is_compound(word));
    for text in from_sentences.chain(from_lexicon) {
        let form = SimplifiedForm::of_compound(&tokenize(text));
        insertion.execute([form.as_str(), text])?;
    }
    Ok(())
}

/// Tells whether a word of the lexicon holds several words, as "peut-être" and
/// "aujourd'hui" do.
fn is_compound(word: &str) -> bool {
    !word.contains(char::is_whitespace) && tokenize(word).len() > 1
}

/// Inserts the entries of the lexicon that hold words separated by spaces. The
/// compounds have to be inserted before: "week end" is left out, because
/// "week-end" is one of them.
fn insert_expressions(connection: &Connection, lexicon: &Lexicon) -> Result<()> {
    let mut insertion = connection.prepare(
        "INSERT INTO expressions (form, text, frequency)
         SELECT ?, ?, ? WHERE NOT EXISTS (SELECT 1 FROM compounds WHERE text = ?)",
    )?;
    for (text, word) in lexicon.iter().filter(|(text, _)| text.contains(' ')) {
        let form = SimplifiedForm::of_expression(text.split(' '));
        let compound = text.replace(' ', HYPHEN);
        insertion.execute(params![form.as_str(), text, word.frequency, compound])?;
    }
    Ok(())
}

fn insert_pronunciations(connection: &Connection, lexicon: &Lexicon) -> Result<()> {
    let mut insertion =
        connection.prepare("INSERT INTO pronunciations (pronunciation, text) VALUES (?, ?)")?;
    for (text, word) in lexicon {
        for pronunciation in &word.pronunciations {
            insertion.execute([pronunciation.as_str(), text])?;
        }
    }
    Ok(())
}

fn insert_verb_forms(connection: &Connection, lexicon: &Lexicon) -> Result<()> {
    let mut insertion =
        connection.prepare("INSERT OR IGNORE INTO verb_forms (text, infinitive) VALUES (?, ?)")?;
    for (text, word) in lexicon {
        // A verb can have several moods with the same form.
        for form in &word.verb_forms {
            insertion.execute([text, &form.infinitive])?;
        }
    }
    Ok(())
}

fn insert_verb_homophones(connection: &Connection, lexicon: &Lexicon) -> Result<()> {
    let mut insertion =
        connection.prepare("INSERT INTO verb_homophones (text, other) VALUES (?, ?)")?;
    for (text, other) in find_homophones(lexicon) {
        insertion.execute([text, other])?;
    }
    Ok(())
}

fn insert_english_words(connection: &Connection, words: &[EnglishWord]) -> Result<()> {
    let total: u64 = words.iter().map(|word| word.count).sum();
    let mut insertion =
        connection.prepare("INSERT INTO english_words (text, probability) VALUES (?, ?)")?;
    for word in words.iter().filter(|word| word.count >= MIN_ENGLISH_COUNT) {
        insertion.execute(params![word.text, word.count as f64 / total as f64])?;
    }
    Ok(())
}

/// Inserts the probability of each last grapheme of a sequence after the others,
/// and the graphemes themselves.
fn insert_graphemes(
    connection: &Connection,
    probabilities: &BTreeMap<Vec<Grapheme>, f64>,
) -> Result<()> {
    let markers = [Grapheme::start(), Grapheme::end()];
    let ids = number_graphemes(probabilities.keys(), &markers);
    let mut grapheme_insertion =
        connection.prepare("INSERT INTO graphemes (id, letters, sounds) VALUES (?, ?, ?)")?;
    for (grapheme, id) in &ids {
        grapheme_insertion.execute(params![id.0, grapheme.letters, grapheme.sounds])?;
    }
    let mut sequence_insertion = connection.prepare(
        "INSERT INTO grapheme_sequences (context, grapheme, probability) VALUES (?, ?, ?)",
    )?;
    for (sequence, probability) in probabilities {
        let (last, context) = sequence.split_last().context("a sequence is empty")?;
        let context = write_context(context.iter().map(|grapheme| ids[grapheme]));
        sequence_insertion.execute(params![context, ids[last].0, probability])?;
    }
    Ok(())
}

fn number_graphemes<'a>(
    sequences: impl Iterator<Item = &'a Vec<Grapheme>>,
    markers: &'a [Grapheme],
) -> BTreeMap<&'a Grapheme, GraphemeId> {
    let graphemes: BTreeSet<_> = sequences.flatten().chain(markers).collect();
    graphemes.into_iter().zip((0..).map(GraphemeId)).collect()
}

fn insert_pairs(connection: &Connection, triples: &HashMap<[EntryId; 3], u32>) -> Result<()> {
    let mut insertion = connection.prepare(
        "INSERT INTO pairs (first, second, preceding_words, following_count, following_words)
         VALUES (?, ?, ?, ?, ?)",
    )?;
    for ([first, second], pair) in count_around_pairs(triples) {
        insertion.execute(params![
            first.0,
            second.0,
            pair.preceding_words,
            pair.following_count,
            pair.following_words
        ])?;
    }
    Ok(())
}

/// What the sentences hold around a pair of entries.
#[derive(Default)]
struct PairSurroundings {
    preceding_words: u32,
    following_count: u32,
    following_words: u32,
}

fn count_around_pairs(
    triples: &HashMap<[EntryId; 3], u32>,
) -> BTreeMap<[EntryId; 2], PairSurroundings> {
    let mut pairs: BTreeMap<_, PairSurroundings> = BTreeMap::new();
    for ([first, second, third], count) in triples {
        pairs.entry([*second, *third]).or_default().preceding_words += 1;
        let before = pairs.entry([*first, *second]).or_default();
        before.following_count += count;
        before.following_words += 1;
    }
    pairs
}

/// Counts what follows each entry in the pairs.
fn update_entry_followers(connection: &Connection) -> Result<()> {
    connection.execute(
        "UPDATE entries
         SET surrounding_pairs = followers.pairs, following_words = followers.words
         FROM (
             SELECT first, sum(preceding_words) AS pairs, count(*) AS words
             FROM pairs WHERE preceding_words > 0 GROUP BY first
         ) AS followers
         WHERE entries.id = followers.first",
        [],
    )?;
    Ok(())
}

/// Counts the categories after each entry.
fn insert_category_pairs(connection: &Connection) -> Result<()> {
    connection.execute(
        "INSERT INTO category_pairs (first, category, count)
         SELECT triples.second, entries.category, sum(triples.count)
         FROM triples JOIN entries ON entries.id = triples.third
         WHERE entries.category IS NOT NULL
         GROUP BY triples.second, entries.category",
        [],
    )?;
    Ok(())
}

fn insert_triples(connection: &Connection, triples: &HashMap<[EntryId; 3], u32>) -> Result<()> {
    let mut insertion = connection
        .prepare("INSERT INTO triples (first, second, third, count) VALUES (?, ?, ?, ?)")?;
    let mut sorted: Vec<_> = triples.iter().collect();
    sorted.sort_unstable();
    for ([first, second, third], count) in sorted {
        insertion.execute(params![first.0, second.0, third.0, count])?;
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::verb_forms::Mood;

    pub fn build(sentences: &[&str], lexicon: &[(&str, f64)]) -> Model {
        build_with_english(sentences, lexicon, &[])
    }

    pub fn build_with_english(
        sentences: &[&str],
        lexicon: &[(&str, f64)],
        english_words: &[(&str, u64)],
    ) -> Model {
        let sources = ModelSources {
            sentences: sentences.iter().map(|text| text.to_string()).collect(),
            lexicon: lexicon
                .iter()
                .map(|(word, frequency)| (word.to_string(), build_word(*frequency)))
                .collect(),
            english_words: english_words
                .iter()
                .map(|(text, count)| EnglishWord {
                    text: text.to_string(),
                    count: *count,
                })
                .collect(),
            ..ModelSources::default()
        };
        build_model(Connection::open_in_memory().unwrap(), &sources).unwrap()
    }

    /// Builds a model from verbs and the infinitive of each one.
    pub fn build_with_verbs(verbs: &[(&str, &str)]) -> Model {
        let sources = ModelSources {
            sentences: vec!["Oui.".to_owned()],
            lexicon: verbs
                .iter()
                .map(|(word, infinitive)| {
                    let form = VerbForm {
                        infinitive: infinitive.to_string(),
                        mood: Mood::Conjugated,
                        phonemes: String::new(),
                    };
                    let word_data = LexiconWord {
                        verb_forms: [form].into(),
                        ..build_word(1.0)
                    };
                    (word.to_string(), word_data)
                })
                .collect(),
            ..ModelSources::default()
        };
        build_model(Connection::open_in_memory().unwrap(), &sources).unwrap()
    }

    pub fn build_word(frequency: f64) -> LexiconWord {
        LexiconWord {
            frequency,
            ..LexiconWord::default()
        }
    }

    #[test]
    fn open_rejects_the_model_of_another_version() {
        let directory = TempDir::new().unwrap();
        let path = directory.path().join("model.sqlite");
        let connection = Connection::open(&path).unwrap();
        let sources = ModelSources {
            sentences: vec!["Oui.".to_owned()],
            lexicon: [("oui".to_owned(), build_word(1.0))].into(),
            ..ModelSources::default()
        };
        let model = build_model(connection, &sources).unwrap();

        assert!(Model::exists(&path).unwrap());
        assert!(Model::open(&path).is_ok());

        let other_version = MODEL_VERSION + 1;
        model
            .connection
            .pragma_update(None, "user_version", other_version)
            .unwrap();

        assert!(!Model::exists(&path).unwrap());
        assert!(Model::open(&path).is_err());
    }
}
