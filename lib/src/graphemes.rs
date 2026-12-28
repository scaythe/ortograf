//! The graphemes: the groups of letters of the French words, with their sounds,
//! and how often they follow each other.

use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, Result};
use unicode_normalization::UnicodeNormalization;

/// Number of graphemes that tell which one can follow them.
pub const CONTEXT_LENGTH: usize = 2;
/// A rarer grapheme is often an error of the source, or belongs to a foreign
/// word.
pub const MIN_GRAPHEME_COUNT: usize = 3;

/// A group of letters and its sounds, as in "eau" read "o". A silent letter has
/// no sound.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Grapheme {
    pub letters: String,
    pub sounds: String,
}

impl Grapheme {
    /// Reads the notation of Lexique, where "#" is the absence of sound.
    pub fn from_lexique(letters: &str, phonemes: &str) -> Self {
        Self {
            letters: simplify_letters(letters),
            sounds: phonemes.chars().filter_map(simplify_phoneme).collect(),
        }
    }

    /// Returns the marker of the start of a word.
    pub fn start() -> Self {
        Self::mark("<start>")
    }

    /// Returns the marker of the end of a word.
    pub fn end() -> Self {
        Self::mark("<end>")
    }

    fn mark(marker: &str) -> Self {
        Self {
            letters: marker.to_owned(),
            sounds: String::new(),
        }
    }
}

/// Reads the graphemes of a word with their sounds, such as "ch-S.â-a.t-t.eau-o".
pub fn split_graphemes(association: &str) -> Result<Vec<Grapheme>> {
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

/// Only keeps the accents that change the sound of a letter.
pub fn simplify_letters(text: &str) -> String {
    text.to_lowercase()
        .replace('œ', "oe")
        .replace(['è', 'ê', 'ë'], "é")
        .chars()
        .map(|letter| match letter {
            'é' | 'ç' => letter,
            _ => letter.nfd().next().unwrap_or(letter),
        })
        .collect()
}

/// Writes the close sounds, such as those of "é" and "è", in the same way.
pub fn simplify_phoneme(phoneme: char) -> Option<char> {
    match phoneme {
        '°' | '#' => None,
        'O' => Some('o'),
        'e' => Some('E'),
        '9' => Some('2'),
        '1' => Some('5'),
        '8' => Some('y'),
        'j' => Some('i'),
        'w' => Some('u'),
        'G' => Some('g'),
        _ => Some(phoneme),
    }
}

/// Some graphemes that follow each other. The last one follows the others, its
/// context.
type GraphemeSequence = Vec<Grapheme>;

/// Returns the probability of each last grapheme of a sequence after its
/// context, for all the lengths of context, from words split into graphemes.
pub fn compute_probabilities(words: &[Vec<Grapheme>]) -> BTreeMap<GraphemeSequence, f64> {
    let counts = count_sequences(&drop_words_with_rare_graphemes(words));
    let mut totals: HashMap<&[Grapheme], u32> = HashMap::new();
    for (sequence, count) in &counts {
        *totals.entry(find_context(sequence)).or_default() += count;
    }
    counts
        .iter()
        .map(|(sequence, count)| {
            let total = totals[find_context(sequence)];
            (sequence.clone(), f64::from(*count) / f64::from(total))
        })
        .collect()
}

/// Leaves out the words that hold a rare grapheme.
fn drop_words_with_rare_graphemes(words: &[Vec<Grapheme>]) -> Vec<&[Grapheme]> {
    let mut counts: HashMap<&Grapheme, usize> = HashMap::new();
    for grapheme in words.iter().flatten() {
        *counts.entry(grapheme).or_default() += 1;
    }
    let is_common = |grapheme: &Grapheme| counts[grapheme] >= MIN_GRAPHEME_COUNT;
    words
        .iter()
        .map(Vec::as_slice)
        .filter(|word| word.iter().all(is_common))
        .collect()
}

fn count_sequences(words: &[&[Grapheme]]) -> BTreeMap<GraphemeSequence, u32> {
    let mut counts = BTreeMap::new();
    for word in words {
        let marked = add_markers(word);
        for sequence in (1..=CONTEXT_LENGTH + 1).flat_map(|length| marked.windows(length)) {
            count_sequence(&mut counts, sequence);
        }
    }
    counts
}

fn add_markers(word: &[Grapheme]) -> Vec<Grapheme> {
    let mut marked = vec![Grapheme::start(); CONTEXT_LENGTH];
    marked.extend_from_slice(word);
    marked.push(Grapheme::end());
    marked
}

fn count_sequence(counts: &mut BTreeMap<GraphemeSequence, u32>, sequence: &[Grapheme]) {
    // The start of a word follows nothing.
    if sequence.last() == Some(&Grapheme::start()) {
        return;
    }
    *counts.entry(sequence.to_vec()).or_default() += 1;
}

fn find_context(sequence: &[Grapheme]) -> &[Grapheme] {
    &sequence[..sequence.len() - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_probabilities_depends_on_the_preceding_graphemes() {
        let read = |letters, sounds| Grapheme::from_lexique(letters, sounds);
        let ca = vec![read("c", "k"), read("a", "a")];
        let ce = vec![read("c", "s"), read("e", "°")];
        let words = [vec![ca; 3], vec![ce; 6]].concat();

        let actual = compute_probabilities(&words);

        let start = Grapheme::start();
        assert_eq!(
            actual[&vec![start.clone(), start, read("c", "k")]],
            1.0 / 3.0
        );
        assert_eq!(actual[&vec![read("c", "k"), read("a", "a")]], 1.0);
        // The nine words hold 18 graphemes and nine ends.
        assert_eq!(actual[&vec![read("a", "a")]], 3.0 / 27.0);
    }

    #[test]
    fn compute_probabilities_leaves_out_the_words_with_a_rare_grapheme() {
        let word = vec![Grapheme::from_lexique("a", "o")];

        assert!(compute_probabilities(&[word]).is_empty());
    }
}
