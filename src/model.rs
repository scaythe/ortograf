//! The model: a database that holds the dictionary and the statistics.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, Statement, params};

use crate::counts::{CountedEntry, EntryKind, SequenceCounts, count_sequences};
use crate::dictionary::Dictionary;
use crate::simplify::SimplifiedForm;
use crate::statistics::{EntryId, Statistics};
use crate::tokens::tokenize;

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

const SCHEMA: &str = "
    CREATE TABLE entries (
        id INTEGER PRIMARY KEY,
        text TEXT NOT NULL UNIQUE,
        -- NULL for the entries that are not words, such as punctuation.
        form TEXT,
        count INTEGER NOT NULL,
        probability REAL NOT NULL,
        is_name INTEGER NOT NULL
    );
    -- The compounds, by the simplified form of their words written together.
    CREATE TABLE compounds (form TEXT, text TEXT, PRIMARY KEY (form, text)) WITHOUT ROWID;
    CREATE TABLE pairs (
        first INTEGER, second INTEGER, count INTEGER NOT NULL,
        PRIMARY KEY (first, second)
    ) WITHOUT ROWID;
    CREATE TABLE triples (
        first INTEGER, second INTEGER, third INTEGER, count INTEGER NOT NULL,
        PRIMARY KEY (first, second, third)
    ) WITHOUT ROWID;
";
const FORM_INDEX: &str = "CREATE INDEX entries_form ON entries (form)";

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
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("cannot open the model {}", path.display()))?;
        // Without a transaction, SQLite would lock the file at each query, which
        // takes most of the time of a correction.
        connection.execute_batch("BEGIN")?;
        Ok(Self { connection })
    }

    pub fn dictionary(&self) -> Dictionary<'_> {
        Dictionary::new(&self.connection)
    }

    pub fn statistics(&self) -> Statistics<'_> {
        Statistics::new(&self.connection)
    }
}

/// The frequency of each word of a lexicon, in any unit. The order of the words
/// makes the same data always give the same model.
pub type Lexicon = BTreeMap<String, f64>;

/// Builds a model in an empty database, from correct French sentences and from
/// a lexicon.
pub fn build_model(
    mut connection: Connection,
    sentences: &[String],
    lexicon: &Lexicon,
) -> Result<Model> {
    let mut counts = count_sequences(sentences);
    counts.add_words(lexicon.keys());
    let transaction = connection.transaction()?;
    transaction.execute_batch(SCHEMA)?;
    insert_entries(&transaction, &counts, lexicon)?;
    insert_compounds(&transaction, &counts.compounds, lexicon)?;
    insert_pairs(&transaction, &counts.pairs)?;
    insert_triples(&transaction, &counts.triples)?;
    transaction.execute_batch(FORM_INDEX)?;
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
    let known = counts
        .entries
        .iter()
        .filter(|entry| is_known(entry, lexicon) && !is_misspelled(entry, &misspellings));
    for entry in known {
        insert_entry(&mut insertion, entry, probabilities.compute(entry))?;
    }
    Ok(())
}

fn is_known(entry: &CountedEntry, lexicon: &Lexicon) -> bool {
    entry.kind == EntryKind::Mark
        || entry.count >= MIN_COUNT_OUTSIDE_LEXICON
        || lexicon.contains_key(&entry.text)
}

/// Returns the simplified spellings of the lexicon that are not words of it.
fn find_misspellings(lexicon: &Lexicon) -> HashSet<String> {
    lexicon
        .keys()
        .map(|word| SimplifiedForm::of(word).as_str().to_owned())
        .filter(|form| !lexicon.contains_key(form))
        .collect()
}

/// Tells whether the sentences hold a misspelled word of the lexicon, such as
/// "etre". The correction would take it for a correct word.
fn is_misspelled(entry: &CountedEntry, misspellings: &HashSet<String>) -> bool {
    entry.kind == EntryKind::Word && !entry.is_name() && misspellings.contains(&entry.text)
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
            lexicon_total: lexicon.values().sum(),
            sentences_total: counts
                .entries
                .iter()
                .map(|entry| f64::from(entry.count))
                .sum(),
        }
    }

    fn compute(&self, entry: &CountedEntry) -> f64 {
        let in_sentences = f64::from(entry.count) / self.sentences_total;
        let frequency = self.lexicon.get(&entry.text).copied().unwrap_or(0.0);
        let in_lexicon = frequency / self.lexicon_total;
        SENTENCES_WEIGHT * in_sentences
            + (1.0 - SENTENCES_WEIGHT) * in_lexicon
            + MIN_WORD_PROBABILITY
    }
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

fn insert_pairs(connection: &Connection, pairs: &HashMap<[EntryId; 2], u32>) -> Result<()> {
    let mut insertion =
        connection.prepare("INSERT INTO pairs (first, second, count) VALUES (?, ?, ?)")?;
    let mut sorted: Vec<_> = pairs.iter().collect();
    sorted.sort_unstable();
    for ([first, second], count) in sorted {
        insertion.execute(params![first.0, second.0, count])?;
    }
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
    use super::*;

    pub fn build(sentences: &[&str], lexicon: &[(&str, f64)]) -> Model {
        let sentences: Vec<_> = sentences.iter().map(|text| text.to_string()).collect();
        let lexicon = lexicon
            .iter()
            .map(|(word, f)| (word.to_string(), *f))
            .collect();
        build_model(Connection::open_in_memory().unwrap(), &sentences, &lexicon).unwrap()
    }
}
