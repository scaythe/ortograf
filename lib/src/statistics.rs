//! How often the words and the punctuation marks follow each other in French.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Row};

use crate::categories::CategoryId;

pub const SENTENCE_START: &str = "<start>";
/// Stands for any text that is not to be corrected.
pub const VERBATIM: &str = "<verbatim>";

/// Probability of a word that the model does not know.
pub const UNKNOWN_WORD_PROBABILITY: f64 = 1e-8;
/// What is removed from the count of each sequence met, and shared between all the
/// words, met or not. The usual value is about 0.75. A greater one relies less on
/// the sequences met only once.
const DISCOUNT: f64 = 0.9;

/// Weight, in occurrences, of the usual probability of a category against its
/// probability after an entry. It matters after the rare entries.
const USUAL_CATEGORY_WEIGHT: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryId(pub u32);

/// A known word, a punctuation mark, a number, or a marker, such as the start of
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

/// What was met after one or two entries.
#[derive(Default)]
struct Followers {
    /// The sum of the counts of the sequences.
    count: u32,
    /// The number of different words.
    words: u32,
}

impl Followers {
    /// Computes the probability of a word from the count of its sequence, and from
    /// its probability after one entry less (Kneser-Ney smoothing). The more
    /// different words were met, the more this second probability matters.
    fn interpolate(&self, count: u32, shorter_probability: f64) -> f64 {
        if self.count == 0 {
            return shorter_probability;
        }
        let total = f64::from(self.count);
        let discounted = (f64::from(count) - DISCOUNT).max(0.0) / total;
        let shared = DISCOUNT * f64::from(self.words) / total;
        discounted + shared * shorter_probability
    }
}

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
        let probability = match preceding {
            [Some(first), Some(second)] => self.compute_after_two(first, second, entry)?,
            [None, Some(second)] => self.compute_after_one(second, entry)?,
            [_, None] => entry.map_or(UNKNOWN_WORD_PROBABILITY, |entry| entry.probability),
        };
        Ok(probability.ln())
    }

    fn compute_after_two(
        &self,
        first: EntryId,
        second: EntryId,
        entry: Option<&Entry>,
    ) -> Result<f64> {
        let count = match entry {
            Some(entry) => self.count_triple(first, second, entry.id)?,
            None => 0,
        };
        let followers = self.count_pair_followers(first, second)?;
        Ok(followers.interpolate(count, self.compute_after_one(second, entry)?))
    }

    fn compute_after_one(&self, previous: EntryId, entry: Option<&Entry>) -> Result<f64> {
        let (count, usual_probability) = match entry {
            Some(entry) => (
                self.count_words_before(previous, entry.id)?,
                self.compute_after_category(previous, entry)?,
            ),
            None => (0, UNKNOWN_WORD_PROBABILITY),
        };
        let followers = self.count_entry_followers(previous)?;
        Ok(followers.interpolate(count, usual_probability))
    }

    /// Computes the probability of an entry after another from its category. An
    /// infinitive is more probable when other infinitives were met there.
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

    fn count_entry_followers(&self, id: EntryId) -> Result<Followers> {
        let mut query = self.connection.prepare_cached(
            "SELECT surrounding_pairs AS count, following_words AS words
             FROM entries WHERE id = ?",
        )?;
        Ok(query.query_row([id.0], read_followers)?)
    }

    fn count_pair_followers(&self, first: EntryId, second: EntryId) -> Result<Followers> {
        let mut query = self.connection.prepare_cached(
            "SELECT following_count AS count, following_words AS words
             FROM pairs WHERE first = ? AND second = ?",
        )?;
        let followers = query.query_row([first.0, second.0], read_followers);
        Ok(followers.optional()?.unwrap_or_default())
    }

    /// Counts the different words met before a pair.
    fn count_words_before(&self, first: EntryId, second: EntryId) -> Result<u32> {
        let mut query = self
            .connection
            .prepare_cached("SELECT preceding_words FROM pairs WHERE first = ? AND second = ?")?;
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

fn read_followers(row: &Row) -> rusqlite::Result<Followers> {
    Ok(Followers {
        count: row.get("count")?,
        words: row.get("words")?,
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
    fn score_of_a_word_never_met_depends_on_how_many_words_were_met() {
        let model = build(
            &[
                "il a faim",
                "il a faim",
                "il a faim",
                "il est grand",
                "il est là",
                "il est ici",
            ],
            &[("mer", 1.0)],
        );
        let statistics = model.statistics();
        let find = |text| statistics.find_entry(text).unwrap().unwrap();
        let never_met = find("mer");

        for entry in [Some(&never_met), None] {
            let score_after = |verb| {
                let preceding = [Some(find("il").id), Some(find(verb).id)];
                statistics.score(preceding, entry).unwrap()
            };

            assert!(score_after("est") > score_after("a"), "{entry:?}");
        }
    }

    #[test]
    fn score_prefers_a_word_met_in_several_contexts() {
        let model = build(
            &[
                "un chat dort",
                "le chat dort",
                "ce chat dort",
                "un chat mange",
                "un chat mange",
                "un chat mange",
            ],
            &[("mon", 1.0)],
        );
        let statistics = model.statistics();
        let find = |text| statistics.find_entry(text).unwrap().unwrap();
        let after_mon_chat = [Some(find("mon").id), Some(find("chat").id)];

        let in_several = statistics
            .score(after_mon_chat, Some(&find("dort")))
            .unwrap();
        let in_one = statistics
            .score(after_mon_chat, Some(&find("mange")))
            .unwrap();

        assert!(in_several > in_one);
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
