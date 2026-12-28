//! The language model: the known French words, and how often they follow each
//! other.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, Statement, params};

use crate::simplify::SimplifiedForm;
use crate::tokens::{HYPHEN, Token, TokenKind, normalize_word, tokenize};

const SENTENCE_START: &str = "<start>";
const SENTENCE_END: &str = "<end>";
const VERBATIM: &str = "<verbatim>";

/// A word of the sentences that the lexicon lacks is known from this count on.
/// Rarer ones are often misspelled.
const MIN_COUNT_OUTSIDE_LEXICON: u32 = 3;
/// A word is a name when the sentences hold it with a capital, elsewhere than at
/// their start, at least this many times, and in more than this share of its
/// occurrences.
const MIN_NAME_COUNT: u32 = 3;
const MIN_NAME_SHARE: f64 = 0.9;
/// A compound that the lexicon lacks is known from this count on.
const MIN_COMPOUND_COUNT: u32 = 3;
/// Weight of the sentences in the probability of a word, against the lexicon.
const SENTENCES_WEIGHT: f64 = 0.7;
/// Probability of a known word that is absent from the sentences and that the
/// lexicon never met.
const MIN_WORD_PROBABILITY: f64 = 1e-9;
/// Probability of a word that the model does not know.
const UNKNOWN_WORD_PROBABILITY: f64 = 1e-8;
/// Factor applied each time that a sequence was never met, and that the model
/// uses one word of context less ("stupid backoff").
const BACKOFF: f64 = 0.4;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryId(u32);

/// A known word, a punctuation mark, a number, or a marker, such as the end of
/// a sentence.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelEntry {
    pub id: EntryId,
    /// The text in lowercase.
    pub text: String,
    /// Tells whether the word takes a capital inside a sentence.
    pub is_name: bool,
    probability: f64,
}

/// The two entries before an entry, the nearest last. `None` is an unknown
/// word.
pub type PrecedingEntries = [Option<EntryId>; 2];

pub struct LanguageModel {
    connection: Connection,
}

impl LanguageModel {
    pub fn open(path: &Path) -> Result<Self> {
        if !path.exists() {
            bail!(
                "no model in {}: run \"ortograf build\" first",
                path.display()
            );
        }
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("cannot open the model {}", path.display()))?;
        Ok(Self { connection })
    }

    /// Finds an entry by its text, as `normalize_word` writes it.
    pub fn find_entry(&self, text: &str) -> Result<Option<ModelEntry>> {
        let mut query = self
            .connection
            .prepare_cached("SELECT id, text, is_name, probability FROM entries WHERE text = ?")?;
        Ok(query.query_row([text], read_entry).optional()?)
    }

    /// Returns the words that have this simplified form.
    pub fn find_readings(&self, form: &SimplifiedForm) -> Result<Vec<ModelEntry>> {
        let mut query = self.connection.prepare_cached(
            "SELECT id, text, is_name, probability FROM entries WHERE form = ? ORDER BY id",
        )?;
        let entries = query.query_map([form.as_str()], read_entry)?;
        Ok(entries.collect::<Result<_, _>>()?)
    }

    /// Returns the texts of the compounds, such as "peut-être", whose words
    /// written together have this simplified form.
    pub fn find_compounds(&self, form: &SimplifiedForm) -> Result<Vec<String>> {
        let mut query = self
            .connection
            .prepare_cached("SELECT text FROM compounds WHERE form = ? ORDER BY text")?;
        let texts = query.query_map([form.as_str()], |row| row.get("text"))?;
        Ok(texts.collect::<Result<_, _>>()?)
    }

    pub fn find_verbatim(&self) -> Result<ModelEntry> {
        self.find_marker(VERBATIM)
    }

    pub fn find_sentence_end(&self) -> Result<ModelEntry> {
        self.find_marker(SENTENCE_END)
    }

    pub fn find_start_entries(&self) -> Result<PrecedingEntries> {
        let start = self.find_marker(SENTENCE_START)?.id;
        Ok([Some(start), Some(start)])
    }

    fn find_marker(&self, marker: &str) -> Result<ModelEntry> {
        self.find_entry(marker)?
            .with_context(|| format!("the model lacks {marker}: build it again"))
    }

    /// Returns the logarithm of the probability of an entry after others.
    /// `None` is an unknown entry.
    pub fn score(&self, preceding: PrecedingEntries, entry: Option<&ModelEntry>) -> Result<f64> {
        let Some(entry) = entry else {
            return Ok((BACKOFF * BACKOFF * UNKNOWN_WORD_PROBABILITY).ln());
        };
        let probability = match preceding {
            [Some(first), Some(second)] => self.compute_after_two(first, second, entry)?,
            [None, Some(second)] => BACKOFF * self.compute_after_one(second, entry)?,
            [_, None] => BACKOFF * BACKOFF * entry.probability,
        };
        Ok(probability.ln())
    }

    fn compute_after_two(
        &self,
        first: EntryId,
        second: EntryId,
        entry: &ModelEntry,
    ) -> Result<f64> {
        let triples = self.count_triple(first, second, entry.id)?;
        if triples == 0 {
            return Ok(BACKOFF * self.compute_after_one(second, entry)?);
        }
        Ok(f64::from(triples) / f64::from(self.count_pair(first, second)?))
    }

    fn compute_after_one(&self, previous: EntryId, entry: &ModelEntry) -> Result<f64> {
        let pairs = self.count_pair(previous, entry.id)?;
        if pairs == 0 {
            return Ok(BACKOFF * entry.probability);
        }
        Ok(f64::from(pairs) / f64::from(self.count_entry(previous)?))
    }

    fn count_entry(&self, id: EntryId) -> Result<u32> {
        let mut query = self
            .connection
            .prepare_cached("SELECT count FROM entries WHERE id = ?")?;
        Ok(query.query_row([id.0], |row| row.get(0))?)
    }

    fn count_pair(&self, first: EntryId, second: EntryId) -> Result<u32> {
        let mut query = self
            .connection
            .prepare_cached("SELECT count FROM pairs WHERE first = ? AND second = ?")?;
        let count = query.query_row([first.0, second.0], |row| row.get(0));
        Ok(count.optional()?.unwrap_or(0))
    }

    fn count_triple(&self, first: EntryId, second: EntryId, third: EntryId) -> Result<u32> {
        let mut query = self.connection.prepare_cached(
            "SELECT count FROM triples WHERE first = ? AND second = ? AND third = ?",
        )?;
        let count = query.query_row([first.0, second.0, third.0], |row| row.get(0));
        Ok(count.optional()?.unwrap_or(0))
    }
}

fn read_entry(row: &Row) -> rusqlite::Result<ModelEntry> {
    Ok(ModelEntry {
        id: EntryId(row.get("id")?),
        text: row.get("text")?,
        is_name: row.get("is_name")?,
        probability: row.get("probability")?,
    })
}

/// The frequency of each word of a lexicon, in any unit.
pub type Lexicon = HashMap<String, f64>;

/// Builds a model in an empty database, from correct French sentences and from
/// a lexicon.
pub fn build_model(
    mut connection: Connection,
    sentences: &[String],
    lexicon: &Lexicon,
) -> Result<LanguageModel> {
    let mut counts = count_sequences(sentences);
    counts.add_missing_words(lexicon);
    let transaction = connection.transaction()?;
    transaction.execute_batch(SCHEMA)?;
    insert_entries(&transaction, &counts, lexicon)?;
    insert_compounds(&transaction, &counts.compounds, lexicon)?;
    insert_pairs(&transaction, &counts.pairs)?;
    insert_triples(&transaction, &counts.triples)?;
    transaction.execute_batch(FORM_INDEX)?;
    transaction.commit()?;
    Ok(LanguageModel { connection })
}

/// How often the words and their sequences appear in the sentences.
#[derive(Default)]
struct SequenceCounts {
    entries: Vec<CountedEntry>,
    ids: HashMap<String, EntryId>,
    compounds: HashMap<String, u32>,
    pairs: HashMap<[EntryId; 2], u32>,
    triples: HashMap<[EntryId; 3], u32>,
}

struct CountedEntry {
    id: EntryId,
    text: String,
    kind: EntryKind,
    count: u32,
    /// Occurrences elsewhere than at the start of a sentence.
    count_inside: u32,
    capitals_inside: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    Word,
    /// A punctuation mark, a number or a marker.
    Mark,
}

fn count_sequences(sentences: &[String]) -> SequenceCounts {
    let mut counts = SequenceCounts::default();
    for marker in [SENTENCE_START, SENTENCE_END, VERBATIM] {
        counts.find_or_create_id(marker, EntryKind::Mark);
    }
    for text in sentences {
        for sentence in tokenize(text).split_inclusive(Token::ends_sentence) {
            counts.add_sentence(sentence);
        }
    }
    counts
}

impl SequenceCounts {
    fn add_sentence(&mut self, sentence: &[Token]) {
        self.add_sequences(sentence);
        self.add_compounds(sentence);
        self.add_capitals(sentence);
    }

    fn add_sequences(&mut self, sentence: &[Token]) {
        let start = self.add_entry(SENTENCE_START, EntryKind::Mark);
        let mut preceding = [start, start];
        *self.pairs.entry(preceding).or_default() += 1;
        for token in sentence {
            let id = match token.kind {
                TokenKind::Space => continue,
                TokenKind::Word => self.add_entry(&normalize_word(token.text), EntryKind::Word),
                TokenKind::Mark => self.add_entry(token.text, EntryKind::Mark),
                TokenKind::Verbatim | TokenKind::Italic | TokenKind::Code => {
                    self.add_entry(VERBATIM, EntryKind::Mark)
                }
            };
            preceding = self.add_sequence(preceding, id);
        }
        let end = self.add_entry(SENTENCE_END, EntryKind::Mark);
        self.add_sequence(preceding, end);
    }

    fn add_compounds(&mut self, sentence: &[Token]) {
        for compound in find_compounds(sentence) {
            *self.compounds.entry(compound).or_default() += 1;
        }
    }

    fn add_capitals(&mut self, sentence: &[Token]) {
        let words = sentence
            .iter()
            .filter(|token| token.kind == TokenKind::Word);
        for word in words.skip(1) {
            let id = self.find_or_create_id(&normalize_word(word.text), EntryKind::Word);
            let entry = &mut self.entries[id.0 as usize];
            entry.count_inside += 1;
            entry.capitals_inside += u32::from(word.text.starts_with(char::is_uppercase));
        }
    }

    fn add_entry(&mut self, text: &str, kind: EntryKind) -> EntryId {
        let id = self.find_or_create_id(text, kind);
        self.entries[id.0 as usize].count += 1;
        id
    }

    /// The ids follow the order of `entries`.
    fn find_or_create_id(&mut self, text: &str, kind: EntryKind) -> EntryId {
        if let Some(id) = self.ids.get(text) {
            return *id;
        }
        let id = EntryId(u32::try_from(self.entries.len()).expect("fewer than 2^32 words"));
        self.ids.insert(text.to_owned(), id);
        self.entries.push(CountedEntry {
            id,
            text: text.to_owned(),
            kind,
            count: 0,
            count_inside: 0,
            capitals_inside: 0,
        });
        id
    }

    /// Adds the words of the lexicon that the sentences lack, with no
    /// occurrence.
    fn add_missing_words(&mut self, lexicon: &Lexicon) {
        let mut words: Vec<_> = lexicon.keys().collect();
        words.sort_unstable();
        for word in words {
            self.find_or_create_id(word, EntryKind::Word);
        }
    }

    /// Counts the sequences that end with this entry, and returns the entries that
    /// precede the next one.
    fn add_sequence(&mut self, [first, second]: [EntryId; 2], third: EntryId) -> [EntryId; 2] {
        *self.pairs.entry([second, third]).or_default() += 1;
        *self.triples.entry([first, second, third]).or_default() += 1;
        [second, third]
    }
}

/// Returns the words joined by hyphens, normalized.
fn find_compounds(tokens: &[Token]) -> Vec<String> {
    tokens
        .split(|token| !token.is_word_or_hyphen())
        .map(|joined| {
            joined
                .iter()
                .map(|token| normalize_word(token.text))
                .collect()
        })
        .map(|joined: String| trim_hyphens(&joined).to_owned())
        .filter(|joined| joined.contains(HYPHEN))
        .collect()
}

fn trim_hyphens(joined: &str) -> &str {
    joined.trim_start_matches(HYPHEN).trim_end_matches(HYPHEN)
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
    entry.kind == EntryKind::Word && !is_name(entry) && misspellings.contains(&entry.text)
}

fn is_name(entry: &CountedEntry) -> bool {
    let capitals = f64::from(entry.capitals_inside);
    entry.capitals_inside >= MIN_NAME_COUNT
        && capitals > MIN_NAME_SHARE * f64::from(entry.count_inside)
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
        is_name(entry),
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
    compounds: &HashMap<String, u32>,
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
        let form = simplify_compound(&tokenize(text));
        insertion.execute([form.as_str(), text])?;
    }
    Ok(())
}

/// Tells whether a word of the lexicon holds several words, as "peut-être" and
/// "aujourd'hui" do.
fn is_compound(word: &str) -> bool {
    !word.contains(char::is_whitespace) && tokenize(word).len() > 1
}

/// Simplifies the words of a compound, and writes them together.
pub fn simplify_compound(tokens: &[Token]) -> SimplifiedForm {
    let words = tokens.iter().filter(|token| token.kind == TokenKind::Word);
    let joined: String = words
        .map(|word| {
            SimplifiedForm::of(&normalize_word(word.text))
                .as_str()
                .replace('\'', "")
        })
        .collect();
    SimplifiedForm::of(&joined)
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
mod tests {
    use super::*;

    #[test]
    fn find_readings_returns_the_words_of_the_lexicon_and_of_the_sentences() {
        let model = build(&["Où ?", "où", "où"], &[("ou", 1.0)]);

        let words = model.find_readings(&SimplifiedForm::of("ou")).unwrap();

        let actual: Vec<_> = words.iter().map(|word| word.text.as_str()).collect();

        assert_eq!(actual, ["où", "ou"]);
    }

    #[test]
    fn find_entry_ignores_a_rare_word_that_the_lexicon_lacks() {
        let model = build(&["etre", "etre"], &[("être", 1.0)]);

        assert_eq!(model.find_entry("etre").unwrap(), None);
    }

    #[test]
    fn find_entry_ignores_a_misspelled_word_of_the_lexicon() {
        let model = build(&["etre", "etre", "etre", "etre"], &[("être", 1.0)]);

        assert_eq!(model.find_entry("etre").unwrap(), None);
    }

    #[test]
    fn find_compounds_returns_the_compounds_of_the_lexicon_and_of_the_sentences() {
        let model = build(&["est-ce", "est-ce", "est-ce"], &[("aujourd'hui", 1.0)]);

        for (typed, expected) in [("estce", "est-ce"), ("aujourdui", "aujourd'hui")] {
            let actual = model.find_compounds(&SimplifiedForm::of(typed)).unwrap();

            assert_eq!(actual, [expected]);
        }
    }

    #[test]
    fn find_entry_tells_the_names() {
        let model = build(
            &["à Paris", "à Paris", "à Paris", "Mer", "Mer", "Mer"],
            &[("mer", 1.0)],
        );

        for (word, expected) in [("paris", true), ("mer", false)] {
            let actual = model.find_entry(word).unwrap().unwrap().is_name;

            assert_eq!(actual, expected, "{word}");
        }
    }

    #[test]
    fn score_prefers_a_sequence_met_in_the_sentences() {
        let model = build(
            &["il va à la mer"],
            &[("il", 1.0), ("va", 1.0), ("à", 1.0), ("a", 9.0)],
        );
        let find = |text| model.find_entry(text).unwrap().unwrap();
        let after_va = [Some(find("il").id), Some(find("va").id)];

        let met = model.score(after_va, Some(&find("à"))).unwrap();
        let never_met = model.score(after_va, Some(&find("a"))).unwrap();

        assert!(met > never_met);
    }

    fn build(sentences: &[&str], lexicon: &[(&str, f64)]) -> LanguageModel {
        let sentences: Vec<_> = sentences.iter().map(|text| text.to_string()).collect();
        let lexicon = lexicon
            .iter()
            .map(|(word, f)| (word.to_string(), *f))
            .collect();
        build_model(Connection::open_in_memory().unwrap(), &sentences, &lexicon).unwrap()
    }
}
