//! Counts the words of the sentences that a model is built from.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use crate::statistics::{EntryId, SENTENCE_END, SENTENCE_START, VERBATIM};
use crate::tokens::{HYPHEN, Token, TokenKind, tokenize};
use crate::words::normalize_word;

/// A word is a name when the sentences hold it with a capital, elsewhere than at
/// their start, at least this many times, and in more than this share of its
/// occurrences.
const MIN_NAME_COUNT: u32 = 3;
const MIN_NAME_SHARE: f64 = 0.9;

/// How often the words and their sequences appear in the sentences.
#[derive(Default)]
pub struct SequenceCounts {
    pub entries: Vec<CountedEntry>,
    ids: HashMap<String, EntryId>,
    /// The words that hyphens join, such as "est-ce".
    pub compounds: BTreeMap<String, u32>,
    pub pairs: HashMap<[EntryId; 2], u32>,
    pub triples: HashMap<[EntryId; 3], u32>,
}

pub struct CountedEntry {
    pub id: EntryId,
    pub text: String,
    pub kind: EntryKind,
    pub count: u32,
    /// Occurrences elsewhere than at the start of a sentence.
    count_inside: u32,
    capitals_inside: u32,
}

impl CountedEntry {
    /// Tells whether the word takes a capital inside a sentence.
    pub fn is_name(&self) -> bool {
        let capitals = f64::from(self.capitals_inside);
        self.capitals_inside >= MIN_NAME_COUNT
            && capitals > MIN_NAME_SHARE * f64::from(self.count_inside)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Word,
    /// A punctuation mark, a number or a marker.
    Mark,
}

pub fn count_sequences<'a>(sentences: impl IntoIterator<Item = &'a String>) -> SequenceCounts {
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
    /// Adds words with no occurrence, unless the sentences hold them.
    pub fn add_words<'a>(&mut self, words: impl Iterator<Item = &'a String>) {
        for word in words {
            self.find_or_create_id(word, EntryKind::Word);
        }
    }

    /// Returns the entries of a counted sentence, with its start and its end.
    pub fn list_entries(&self, sentence: &[Token]) -> Vec<&CountedEntry> {
        let described = sentence.iter().filter_map(describe_token);
        let texts = [Cow::from(SENTENCE_START)]
            .into_iter()
            .chain(described.map(|(text, _)| text))
            .chain([Cow::from(SENTENCE_END)]);
        texts
            .map(|text| &self.entries[self.ids[text.as_ref()].0 as usize])
            .collect()
    }

    pub fn count_pair(&self, pair: [&CountedEntry; 2]) -> u32 {
        let ids = pair.map(|entry| entry.id);
        self.pairs.get(&ids).copied().unwrap_or(0)
    }

    fn add_sentence(&mut self, sentence: &[Token]) {
        self.add_sequences(sentence);
        self.add_compounds(sentence);
        self.add_capitals(sentence);
    }

    fn add_sequences(&mut self, sentence: &[Token]) {
        let start = self.add_entry(SENTENCE_START, EntryKind::Mark);
        let mut preceding = [start, start];
        *self.pairs.entry(preceding).or_default() += 1;
        for (text, kind) in sentence.iter().filter_map(describe_token) {
            let id = self.add_entry(&text, kind);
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

    /// Counts the sequences that end with this entry, and returns the entries that
    /// precede the next one.
    fn add_sequence(&mut self, [first, second]: [EntryId; 2], third: EntryId) -> [EntryId; 2] {
        *self.pairs.entry([second, third]).or_default() += 1;
        *self.triples.entry([first, second, third]).or_default() += 1;
        [second, third]
    }
}

/// Returns the text and the kind of the entry of a token. The spaces have none.
fn describe_token<'a>(token: &Token<'a>) -> Option<(Cow<'a, str>, EntryKind)> {
    match token.kind {
        TokenKind::Space => None,
        TokenKind::Word => Some((normalize_word(token.text).into(), EntryKind::Word)),
        TokenKind::Mark => Some((token.text.into(), EntryKind::Mark)),
        TokenKind::Verbatim | TokenKind::Italic | TokenKind::Code | TokenKind::Quote => {
            Some((VERBATIM.into(), EntryKind::Mark))
        }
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
