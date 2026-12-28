//! How often the words and the punctuation marks follow each other in French.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Row};

use crate::categories::CategoryId;

pub const SENTENCE_START: &str = "<start>";
pub const SENTENCE_END: &str = "<end>";
/// Stands for any text that is not to be corrected.
pub const VERBATIM: &str = "<verbatim>";

/// Probability of a word that the model does not know.
pub const UNKNOWN_WORD_PROBABILITY: f64 = 1e-8;
/// Factor applied each time that a sequence was never met, and that the
/// statistics use one word of context less ("stupid backoff").
const BACKOFF: f64 = 0.4;

/// Weight, in occurrences, of the usual probability of a category against its
/// probability after an entry. It matters after the rare entries.
const USUAL_CATEGORY_WEIGHT: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryId(pub u32);

/// A known word, a punctuation mark, a number, or a marker, such as the end of
/// a sentence.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: EntryId,
    probability: f64,
    category: Option<EntryCategory>,
}

/// The category of an entry, such as the infinitives.
#[derive(Debug, Clone, PartialEq)]
struct EntryCategory {
    id: CategoryId,
    /// The probability of all the entries of the category together.
    probability: f64,
}

/// The two entries before an entry, the nearest last. `None` is an unknown
/// word.
pub type PrecedingEntries = [Option<EntryId>; 2];

pub struct Statistics<'a> {
    connection: &'a Connection,
}

impl<'a> Statistics<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// Finds an entry by its text, as `normalize_word` writes it.
    pub fn find_entry(&self, text: &str) -> Result<Option<Entry>> {
        let mut query = self.connection.prepare_cached(
            "SELECT entries.id, entries.probability,
                     entries.category, categories.probability AS category_probability
                 FROM entries LEFT JOIN categories ON categories.id = entries.category
                 WHERE text = ?",
        )?;
        Ok(query.query_row([text], read_entry).optional()?)
    }

    pub fn find_verbatim(&self) -> Result<Entry> {
        self.find_marker(VERBATIM)
    }

    pub fn find_sentence_end(&self) -> Result<Entry> {
        self.find_marker(SENTENCE_END)
    }

    pub fn find_start_entries(&self) -> Result<PrecedingEntries> {
        let start = self.find_marker(SENTENCE_START)?.id;
        Ok([Some(start), Some(start)])
    }

    fn find_marker(&self, marker: &str) -> Result<Entry> {
        self.find_entry(marker)?
            .with_context(|| format!("the model lacks {marker}: build it again"))
    }

    /// Returns the logarithm of the probability of an entry after others.
    /// `None` is an unknown entry.
    pub fn score(&self, preceding: PrecedingEntries, entry: Option<&Entry>) -> Result<f64> {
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

    fn compute_after_two(&self, first: EntryId, second: EntryId, entry: &Entry) -> Result<f64> {
        let triples = self.count_triple(first, second, entry.id)?;
        if triples == 0 {
            return Ok(BACKOFF * self.compute_after_one(second, entry)?);
        }
        Ok(f64::from(triples) / f64::from(self.count_pair(first, second)?))
    }

    fn compute_after_one(&self, previous: EntryId, entry: &Entry) -> Result<f64> {
        let pairs = self.count_pair(previous, entry.id)?;
        if pairs == 0 {
            return Ok(BACKOFF * self.compute_after_category(previous, entry)?);
        }
        Ok(f64::from(pairs) / f64::from(self.count_entry(previous)?))
    }

    /// Computes the probability of an entry never met after another. An infinitive
    /// is more probable when other infinitives were met there.
    fn compute_after_category(&self, previous: EntryId, entry: &Entry) -> Result<f64> {
        let Some(category) = &entry.category else {
            return Ok(entry.probability);
        };
        let pairs = f64::from(self.count_category_pair(previous, category.id)?);
        let usual_pairs = USUAL_CATEGORY_WEIGHT * category.probability;
        let total = f64::from(self.count_entry(previous)?) + USUAL_CATEGORY_WEIGHT;
        let probability_after_previous = (pairs + usual_pairs) / total;
        Ok(probability_after_previous * entry.probability / category.probability)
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

    fn count_category_pair(&self, first: EntryId, category: CategoryId) -> Result<u32> {
        let mut query = self
            .connection
            .prepare_cached("SELECT count FROM category_pairs WHERE first = ? AND category = ?")?;
        let count = query.query_row([first.0, category.0], |row| row.get(0));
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

fn read_entry(row: &Row) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: EntryId(row.get("id")?),
        probability: row.get("probability")?,
        category: read_category(row)?,
    })
}

fn read_category(row: &Row) -> rusqlite::Result<Option<EntryCategory>> {
    let Some(id) = row.get("category")? else {
        return Ok(None);
    };
    let id = CategoryId(id);
    let probability = row.get("category_probability")?;
    Ok(Some(EntryCategory { id, probability }))
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use crate::categories::Category;
    use crate::model::tests::build;
    use crate::model::{LexiconWord, ModelSources, build_model};

    #[test]
    fn score_prefers_a_sequence_met_in_the_sentences() {
        let model = build(
            &["il va à la mer"],
            &[("il", 1.0), ("va", 1.0), ("à", 1.0), ("a", 9.0)],
        );
        let statistics = model.statistics();
        let find = |text| statistics.find_entry(text).unwrap().unwrap();
        let after_va = [Some(find("il").id), Some(find("va").id)];

        let met = statistics.score(after_va, Some(&find("à"))).unwrap();
        let never_met = statistics.score(after_va, Some(&find("a"))).unwrap();

        assert!(met > never_met);
    }

    #[test]
    fn score_uses_the_category_of_a_word_never_met_after_another() {
        let read = |forms| Category::from_lexique("VER", "", "", forms);
        let build_word = |category| LexiconWord {
            frequency: 1.0,
            categories: [(category, 1.0)].into(),
            ..LexiconWord::default()
        };
        let sources = ModelSources {
            sentences: vec!["il a mangé, il reste à manger".to_owned()],
            lexicon: [
                ("il", Category::from_lexique("PRO:per", "m", "s", "")),
                ("a", Category::from_lexique("AUX", "", "", "ind:pre:3s;")),
                ("à", Category::from_lexique("PRE", "", "", "")),
                ("mangé", read("par:pas;")),
                ("corrigé", read("par:pas;")),
                ("manger", read("inf;")),
                ("corriger", read("inf;")),
            ]
            .map(|(text, category)| (text.to_owned(), build_word(category)))
            .into(),
            ..ModelSources::default()
        };
        let model = build_model(Connection::open_in_memory().unwrap(), &sources).unwrap();
        let statistics = model.statistics();
        let find = |text| statistics.find_entry(text).unwrap().unwrap();
        let score = |previous, text| {
            let preceding = [Some(find("il").id), Some(find(previous).id)];
            statistics.score(preceding, Some(&find(text))).unwrap()
        };

        assert!(score("à", "corriger") > score("a", "corriger"));
        assert!(score("a", "corrigé") > score("à", "corrigé"));
    }
}
