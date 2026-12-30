//! Lists the possible readings of each token of a text. The result only depends
//! on the text, on the model and on the settings.

use std::collections::{BTreeSet, HashSet};

use anyhow::Result;

use crate::deviations::Deviation;
use crate::dictionary::Dictionary;
use crate::elision::{elide_before, strip_elided};
use crate::pronouncer::Pronouncer;
use crate::pronunciation::{SimilarText, find_by_pronunciation, omits_silent_ending};
use crate::settings::Settings;
use crate::simplify::{
    SimplifiedForm, has_diacritics, has_same_letters, lacks_only_diacritics, lacks_only_marks,
    lacks_typed_diacritics,
};
use crate::spelling::find_by_spelling;
use crate::tokens::{APOSTROPHES, HYPHEN, Token, TokenKind, tokenize};
use crate::verb_forms::{find_ending, find_texts_with_other_ending};
use crate::words::{capitalize, copy_style, normalize_word};

/// The elided words that can come before a noun.
const ELIDED_BEFORE_NOUNS: [&str; 3] = ["d", "l", "qu"];
const SINGLE_SPACE: &str = " ";
/// The number of words of the longest expressions of Lexique, such as "fur et à
/// mesure".
const MAX_EXPRESSION_WORDS: usize = 4;
/// The probability that an unknown word is written as it sounds, when it does not
/// have the simplified spelling of any word. Nothing else explains it.
const SOUND_ALONE_PROBABILITY: f64 = 1.0;
/// The probability that an unknown word is written as it sounds, when it has the
/// simplified spelling of another word. "meson" gives "maison" only when it is
/// much more probable than "méson" in the sentence.
const SOUND_BESIDES_SPELLING_PROBABILITY: f64 = 1e-4;
/// The probability that a word written as it sounds lacks the silent letters at
/// the end of a text, when another text sounds the same without them. They often
/// mark the gender or the number, which the typed word then shows.
const OMITTED_ENDING_PROBABILITY: f64 = 0.1;
/// The probability that a form of a verb is typed in place of another one that
/// sounds the same.
const MIXED_ENDING_PROBABILITY: f64 = 0.005;

/// A token with its readings. There is at least one, and a single one is
/// certain.
pub struct TokenReadings<'a> {
    pub token: Token<'a>,
    pub readings: Vec<Reading>,
}

/// A possible text for a token.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub text: String,
    pub parts: Vec<Part>,
    pub origin: Origin,
    /// What the typed word changed in this text. `None` when the text is not a
    /// correction of its spelling.
    pub deviation: Option<Deviation>,
}

/// Where a reading comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Origin {
    /// The typed text, apart from capitals. It is correct in itself.
    Typed,
    /// The typed text, which is unknown or not to be corrected, or a text of the
    /// settings.
    Kept,
    /// A text with the simplified spelling of the typed one.
    Spelling,
    /// A text with the simplified spelling of the typed one, but without all its
    /// diacritics.
    FewerDiacritics,
    /// A text that adds diacritics to a typed word that exists and already has
    /// some.
    MoreDiacritics,
    /// A text with the simplified spelling of a typed word that exists, but with
    /// other letters than it.
    OtherLetters,
    /// A text that sounds like the typed one, with the probability that the typed
    /// one stands for this sound.
    Pronunciation { probability: f64 },
    /// A text that sounds like the typed one, but that replaces its ending by
    /// another one of the same verb.
    VerbForm { probability: f64 },
    /// The typed text, which is an English word, or an elided word before it. The
    /// probability is the one of the word in English texts.
    English { probability: f64 },
    /// The typed text, which is an English word, but which is also a French word
    /// without its diacritics.
    EnglishHomograph { probability: f64 },
}

/// A part of a reading. "l'homme" has two of them. A space has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// A word or a punctuation mark, as `normalize_word` writes it.
    Text(String),
    /// A text that is not to be corrected.
    Verbatim,
}

pub fn find_readings<'a>(
    tokens: &[Token<'a>],
    dictionary: &Dictionary,
    pronouncer: &Pronouncer,
    settings: &Settings,
) -> Result<Vec<TokenReadings<'a>>> {
    let finder = ReadingFinder {
        dictionary,
        pronouncer,
        settings,
        foreign_words: find_foreign_words(tokens),
    };
    let mut readings = Vec::with_capacity(tokens.len());
    for sentence in tokens.split_inclusive(Token::ends_sentence) {
        readings.extend(finder.read_sentence(sentence)?);
    }
    Ok(readings)
}

/// Returns the words marked by a single underscore, which are foreign in the
/// whole text.
fn find_foreign_words(tokens: &[Token]) -> HashSet<String> {
    tokens
        .iter()
        .filter(|token| token.kind == TokenKind::Italic && token.is_marked_once())
        .map(|token| normalize_word(token.content()))
        .collect()
}

struct ReadingFinder<'a> {
    dictionary: &'a Dictionary<'a>,
    pronouncer: &'a Pronouncer<'a>,
    settings: &'a Settings,
    foreign_words: HashSet<String>,
}

impl ReadingFinder<'_> {
    fn read_sentence<'t>(&self, sentence: &[Token<'t>]) -> Result<Vec<TokenReadings<'t>>> {
        let mut readings: Vec<TokenReadings> = Vec::with_capacity(sentence.len());
        while readings.len() < sentence.len() {
            let index = readings.len();
            match self.read_expression(sentence, index)? {
                Some(expression) => readings.extend(expression),
                None => readings.push(self.read_token(sentence, index)?),
            }
        }
        Ok(readings)
    }

    /// Returns the only reading of each token of the longest expression that
    /// starts at this one, such as "sine qua non".
    fn read_expression<'t>(
        &self,
        sentence: &[Token<'t>],
        index: usize,
    ) -> Result<Option<Vec<TokenReadings<'t>>>> {
        let typed = find_separate_words(sentence, index);
        for count in (2..=typed.len()).rev() {
            if let Some(words) = self.find_expression(&typed[..count])? {
                let tokens = &sentence[index..index + 2 * count - 1];
                return Ok(Some(self.write_expression(tokens, &words)?));
            }
        }
        Ok(None)
    }

    /// Returns the words of the most frequent expression that these typed words
    /// can stand for.
    fn find_expression(&self, typed: &[&str]) -> Result<Option<Vec<String>>> {
        if typed
            .iter()
            .any(|word| self.find_imposed_readings(word).is_some())
        {
            return Ok(None);
        }
        let form = SimplifiedForm::of_expression(typed.iter().copied());
        let expressions = self.dictionary.find_expressions(&form)?;
        let split = |text: &String| text.split(' ').map(str::to_owned).collect();
        Ok(expressions.iter().map(split).find(|words: &Vec<String>| {
            has_typed_diacritics(typed, words) && self.allows_letters(typed, words)
        }))
    }

    /// Tells whether the settings allow the letters of an expression, in place of
    /// the typed ones.
    fn allows_letters(&self, typed: &[&str], words: &[String]) -> bool {
        let mut pairs = typed.iter().zip(words);
        self.settings.possible_deviations().simplified_by_rules
            || pairs.all(|(typed, word)| has_same_letters(typed, word))
    }

    /// Writes an expression in the place of its tokens, which are words with a
    /// space between them.
    fn write_expression<'t>(
        &self,
        tokens: &[Token<'t>],
        words: &[String],
    ) -> Result<Vec<TokenReadings<'t>>> {
        let mut words = words.iter();
        let write = |token: &Token<'t>| {
            let reading = match token.kind {
                TokenKind::Space => keep_space(token.text),
                TokenKind::Word
                | TokenKind::Verbatim
                | TokenKind::Italic
                | TokenKind::Code
                | TokenKind::Quote
                | TokenKind::Mark => {
                    let word = words.next().expect("the expression has as many words");
                    self.write_reading(token.text, word, Origin::Spelling)?
                }
            };
            Ok(TokenReadings {
                token: *token,
                readings: vec![reading],
            })
        };
        tokens.iter().map(write).collect()
    }

    fn read_token<'t>(&self, sentence: &[Token<'t>], index: usize) -> Result<TokenReadings<'t>> {
        let token = sentence[index];
        let readings = match token.kind {
            TokenKind::Space => self.read_space(sentence, index)?,
            TokenKind::Word => self.read_word(sentence, index)?,
            TokenKind::Mark => vec![keep(token.text)],
            TokenKind::Verbatim | TokenKind::Italic | TokenKind::Code | TokenKind::Quote => {
                vec![keep_verbatim(token.text)]
            }
        };
        Ok(TokenReadings { token, readings })
    }

    /// A space between two words can stand for the hyphen of a compound.
    fn read_space(&self, sentence: &[Token], index: usize) -> Result<Vec<Reading>> {
        let space = keep_space(sentence[index].text);
        let around = &sentence[index.saturating_sub(1)..sentence.len().min(index + 2)];
        if self.can_be_compound(around)? {
            return Ok(vec![space, keep(HYPHEN)]);
        }
        Ok(vec![space])
    }

    /// Tells whether these tokens are two words, separated by a space, that a
    /// hyphen can join.
    fn can_be_compound(&self, tokens: &[Token]) -> Result<bool> {
        let [before, space, after] = tokens else {
            return Ok(false);
        };
        let are_words = before.kind == TokenKind::Word && after.kind == TokenKind::Word;
        if !are_words || space.text != SINGLE_SPACE {
            return Ok(false);
        }
        let form = SimplifiedForm::of_compound(tokens);
        Ok(!self.dictionary.find_compounds(&form)?.is_empty())
    }

    fn read_word(&self, sentence: &[Token], index: usize) -> Result<Vec<Reading>> {
        let typed = sentence[index].text;
        let compound = normalize_word(&join_compound(sentence, index));
        if self.foreign_words.contains(&compound) {
            return Ok(vec![keep_verbatim(typed)]);
        }
        if let Some(imposed) = self.find_imposed_readings(typed) {
            return Ok(imposed);
        }
        if !self.dictionary.contains(&normalize_word(typed))? {
            return self.read_unknown_word(sentence, index);
        }
        if can_be_name(sentence, index) {
            return Ok(vec![self.write_typed_word(typed)?]);
        }
        let mut readings = self.read_known_word(typed)?;
        for homophone in self.read_verb_homophones(typed)? {
            if readings.iter().all(|found| found.text != homophone.text) {
                readings.push(homophone);
            }
        }
        Ok(readings)
    }

    fn read_known_word(&self, typed: &str) -> Result<Vec<Reading>> {
        if has_diacritics(typed) {
            return self.read_accented_word(typed);
        }
        if SimplifiedForm::of(typed).as_str() != normalize_word(typed) {
            return self.read_by_letters(typed);
        }
        self.read_simplified_word(typed)
    }

    /// Returns the readings of a typed word that exists and has diacritics, but
    /// that can lack others, as "désole" does for "désolé".
    fn read_accented_word(&self, typed: &str) -> Result<Vec<Reading>> {
        let mut readings = vec![self.write_typed_word(typed)?];
        let word = normalize_word(typed);
        for text in self.find_possible_spellings(typed)? {
            if text != word && lacks_only_diacritics(typed, &text) {
                readings.push(self.write_reading(typed, &text, Origin::MoreDiacritics)?);
            }
        }
        Ok(readings)
    }

    /// Returns the readings of a typed word that exists, and that can also be the
    /// simplified spelling of others, as "sale" is for "salle".
    fn read_simplified_word(&self, typed: &str) -> Result<Vec<Reading>> {
        let read = |text: &String| {
            let origin = if lacks_only_marks(typed, text) {
                Origin::Spelling
            } else {
                Origin::OtherLetters
            };
            self.write_reading(typed, text, origin)
        };
        let texts = self.find_possible_spellings(typed)?;
        texts.iter().map(read).collect()
    }

    /// Reads a form of a verb as the others that sound the same, as "mangé" for
    /// "manger".
    fn read_verb_homophones(&self, typed: &str) -> Result<Vec<Reading>> {
        let homophones = self.find_verb_homophones(typed, &[normalize_word(typed)])?;
        self.read_mixed_endings(typed, &homophones)
    }

    /// Returns the forms of verbs that sound the same as one of these texts, when
    /// the typed word has the ending that they replace. There are none if the
    /// settings exclude the mixed endings.
    fn find_verb_homophones(&self, typed: &str, texts: &[String]) -> Result<Vec<String>> {
        if !self.settings.possible_deviations().mixed_verb_endings {
            return Ok(vec![]);
        }
        let typed = normalize_word(typed);
        let mut found = BTreeSet::new();
        for text in texts {
            let homophones = self.dictionary.find_verb_homophones(text)?;
            let replaces_ending = |other: &String| typed.ends_with(find_ending(text, other));
            found.extend(homophones.into_iter().filter(replaces_ending));
        }
        found.retain(|homophone| !texts.contains(homophone));
        Ok(found.into_iter().collect())
    }

    fn read_mixed_endings(&self, typed: &str, texts: &[String]) -> Result<Vec<Reading>> {
        let probability = MIXED_ENDING_PROBABILITY;
        let read =
            |text: &String| self.write_reading(typed, text, Origin::VerbForm { probability });
        texts.iter().map(read).collect()
    }

    /// Returns the readings that the marked words of the text or the settings
    /// impose. An abbreviation can have several ones.
    fn find_imposed_readings(&self, typed: &str) -> Option<Vec<Reading>> {
        if self.foreign_words.contains(&normalize_word(typed)) {
            return Some(vec![keep_verbatim(typed)]);
        }
        if let Some(texts) = self.settings.expand(typed) {
            return Some(keep_all(typed, texts));
        }
        let word = self.settings.find_word(typed)?;
        Some(vec![keep(&copy_style(typed, word))])
    }

    fn read_unknown_word(&self, sentence: &[Token], index: usize) -> Result<Vec<Reading>> {
        let typed = sentence[index].text;
        if typed.chars().count() == 1 {
            return Ok(vec![keep(typed)]);
        }
        let settings_texts = self.find_settings_texts(typed);
        if !settings_texts.is_empty() {
            return Ok(keep_all(typed, &settings_texts));
        }
        let mut readings = self.read_similar_words(sentence, index)?;
        let lacks_diacritics = |reading: &Reading| lacks_only_diacritics(typed, &reading.text);
        if readings.iter().any(lacks_diacritics) {
            readings.extend(self.keep_homograph(sentence, index)?);
        } else {
            readings.extend(self.keep_unknown_word(sentence, index)?);
        }
        Ok(readings)
    }

    /// Returns the word of the settings that has the simplified form of a typed
    /// word. Without such a word, returns the texts that the typed word can stand
    /// for when it is an elided word followed by a word or an abbreviation of the
    /// settings.
    fn find_settings_texts(&self, typed: &str) -> Vec<String> {
        if let Some(word) = self.settings.find_word_by_form(&SimplifiedForm::of(typed)) {
            return vec![word.to_owned()];
        }
        let typed = normalize_word(typed);
        ELIDED_BEFORE_NOUNS
            .iter()
            .filter_map(|elided| Some((elided, strip_elided(&typed, elided)?)))
            .flat_map(|(elided, rest)| self.find_settings_texts_after(elided, rest))
            .collect()
    }

    fn find_settings_texts_after(&self, elided: &str, typed: &str) -> Vec<String> {
        let elide = |text: &str| elide_before(elided, text);
        if let Some(texts) = self.settings.expand(typed) {
            return texts.iter().filter_map(|text| elide(text)).collect();
        }
        let word = self.settings.find_word_by_form(&SimplifiedForm::of(typed));
        word.and_then(elide).into_iter().collect()
    }

    /// Keeps an unknown word that is also a French word without its diacritics, if
    /// it can be an English word or a name.
    fn keep_homograph(&self, sentence: &[Token], index: usize) -> Result<Option<Reading>> {
        let typed = sentence[index].text;
        if let Some(probability) = self.find_english_probability(typed)? {
            return Ok(Some(keep_as(
                typed,
                Origin::EnglishHomograph { probability },
            )));
        }
        Ok(can_be_name(sentence, index).then(|| keep(typed)))
    }

    /// Keeps the letters of an unknown word, but separates an elided word from an
    /// English one, as in "l'underscore".
    fn keep_unknown_word(&self, sentence: &[Token], index: usize) -> Result<Vec<Reading>> {
        let typed = sentence[index].text;
        if let Some(probability) = self.find_english_probability(typed)? {
            return Ok(vec![keep_as(typed, Origin::English { probability })]);
        }
        if can_be_name(sentence, index) {
            return Ok(vec![keep(typed)]);
        }
        let elided_readings = self.read_elided_english_word(typed)?;
        if elided_readings.is_empty() {
            return Ok(vec![keep(typed)]);
        }
        Ok(elided_readings)
    }

    fn read_elided_english_word(&self, typed: &str) -> Result<Vec<Reading>> {
        let word = normalize_word(typed);
        let mut readings = Vec::new();
        for elided in ELIDED_BEFORE_NOUNS {
            readings.extend(self.read_english_word_after(elided, typed, &word)?);
        }
        Ok(readings)
    }

    fn read_english_word_after(
        &self,
        elided: &str,
        typed: &str,
        word: &str,
    ) -> Result<Option<Reading>> {
        let Some(english) = word.strip_prefix(elided) else {
            return Ok(None);
        };
        let Some(text) = elide_before(elided, english) else {
            return Ok(None);
        };
        let read =
            |probability| keep_as(&copy_style(typed, &text), Origin::English { probability });
        Ok(self.find_english_probability(english)?.map(read))
    }

    /// Returns the probability of a typed word in English texts.
    fn find_english_probability(&self, typed: &str) -> Result<Option<f64>> {
        self.dictionary
            .find_english_probability(&normalize_word(typed))
    }

    /// Returns the readings of an unknown word, by its spelling and by its sound.
    /// A name is often not French, so its sound is not used.
    fn read_similar_words(&self, sentence: &[Token], index: usize) -> Result<Vec<Reading>> {
        let typed = sentence[index].text;
        if can_be_name(sentence, index) {
            return self.read_by_letters(typed);
        }
        let texts = find_by_spelling(typed, self.dictionary)?;
        if texts.is_empty() {
            return self.read_by_pronunciation(typed);
        }
        let possible_deviations = self.settings.possible_deviations();
        let texts = possible_deviations.filter_spellings(typed, texts);
        if texts.is_empty() {
            // The search by sound would replace "pome" by a word farther from it
            // than "pomme", such as "paume".
            return Ok(vec![]);
        }
        let homophones = self.find_verb_homophones(typed, &texts)?;
        let mut readings = self.read_texts(typed, &texts)?;
        readings.extend(self.read_mixed_endings(typed, &homophones)?);
        let found_texts = [texts, homophones].concat();
        readings.extend(self.read_by_pronunciation_besides(typed, &found_texts)?);
        Ok(readings)
    }

    /// Returns the readings that only add diacritics, apostrophes or hyphens to
    /// the typed word.
    fn read_by_letters(&self, typed: &str) -> Result<Vec<Reading>> {
        let mut texts = self.find_possible_spellings(typed)?;
        texts.retain(|text| lacks_only_marks(typed, text));
        self.read_texts(typed, &texts)
    }

    /// Returns the texts with the simplified spelling of a typed word that the
    /// settings allow.
    fn find_possible_spellings(&self, typed: &str) -> Result<Vec<String>> {
        let texts = find_by_spelling(typed, self.dictionary)?;
        let possible_deviations = self.settings.possible_deviations();
        Ok(possible_deviations.filter_spellings(typed, texts))
    }

    /// Reads the typed word as each of the texts that have its simplified
    /// spelling.
    fn read_texts(&self, typed: &str, texts: &[String]) -> Result<Vec<Reading>> {
        let read = |text: &String| {
            let origin = if lacks_typed_diacritics(typed, text) {
                Origin::FewerDiacritics
            } else {
                Origin::Spelling
            };
            self.write_reading(typed, text, origin)
        };
        texts.iter().map(read).collect()
    }

    fn read_by_pronunciation(&self, typed: &str) -> Result<Vec<Reading>> {
        let similar_texts = self.find_similar_texts(typed)?;
        self.read_similar_texts(typed, &similar_texts, &[], SOUND_ALONE_PROBABILITY)
    }

    /// Returns the readings by sound of a word that also has the simplified
    /// spelling of others, without the texts already found.
    fn read_by_pronunciation_besides(
        &self,
        typed: &str,
        found_texts: &[String],
    ) -> Result<Vec<Reading>> {
        let mut similar_texts = self.find_similar_texts(typed)?;
        similar_texts.retain(|similar| !found_texts.contains(&similar.text));
        self.read_similar_texts(
            typed,
            &similar_texts,
            found_texts,
            SOUND_BESIDES_SPELLING_PROBABILITY,
        )
    }

    fn find_similar_texts(&self, typed: &str) -> Result<Vec<SimilarText>> {
        if !self.settings.possible_deviations().written_by_sound {
            return Ok(vec![]);
        }
        find_by_pronunciation(typed, self.dictionary, self.pronouncer)
    }

    /// Reads the typed word as each of the texts that sound like it. The other
    /// texts already found can be forms of the same verbs. `sound_probability` is
    /// the probability that the word is written as it sounds.
    fn read_similar_texts(
        &self,
        typed: &str,
        similar_texts: &[SimilarText],
        found_texts: &[String],
        sound_probability: f64,
    ) -> Result<Vec<Reading>> {
        let texts: Vec<_> = similar_texts
            .iter()
            .map(|similar| similar.text.as_str())
            .chain(found_texts.iter().map(String::as_str))
            .collect();
        let texts_with_other_ending = find_texts_with_other_ending(typed, &texts, self.dictionary)?;
        let has_other_ending =
            |similar: &SimilarText| texts_with_other_ending.contains(&similar.text.as_str());
        let read = |similar: &SimilarText| {
            let mut probability = sound_probability * similar.probability;
            if omits_silent_ending(typed, &similar.text, similar_texts) {
                probability *= OMITTED_ENDING_PROBABILITY;
            }
            let origin = if has_other_ending(similar) {
                Origin::VerbForm { probability }
            } else {
                Origin::Pronunciation { probability }
            };
            self.write_reading(typed, &similar.text, origin)
        };
        let allows_mixed_endings = self.settings.possible_deviations().mixed_verb_endings;
        similar_texts
            .iter()
            .filter(|similar| allows_mixed_endings || !has_other_ending(similar))
            .map(read)
            .collect()
    }

    fn write_typed_word(&self, typed: &str) -> Result<Reading> {
        self.write_reading(typed, &normalize_word(typed), Origin::Typed)
    }

    /// Writes a text of the dictionary with the capitals of its names, and in the
    /// style of the typed word.
    fn write_reading(&self, typed: &str, text: &str, origin: Origin) -> Result<Reading> {
        let words: String = tokenize(text)
            .iter()
            .map(|token| self.write_word(token.text))
            .collect::<Result<_>>()?;
        let is_typed = text == normalize_word(typed);
        let origin = if is_typed { Origin::Typed } else { origin };
        Ok(Reading {
            deviation: find_deviation(typed, text, origin),
            ..keep_as(&copy_style(typed, &words), origin)
        })
    }

    fn write_word(&self, word: &str) -> Result<String> {
        if self.dictionary.is_name(word)? {
            return Ok(capitalize(word));
        }
        Ok(word.to_owned())
    }
}

/// Returns what a typed word changed in the text that it stands for.
fn find_deviation(typed: &str, text: &str, origin: Origin) -> Option<Deviation> {
    match origin {
        Origin::Typed | Origin::Kept | Origin::English { .. } | Origin::EnglishHomograph { .. } => {
            None
        }
        Origin::Pronunciation { .. } => Some(Deviation::WrittenBySound),
        Origin::VerbForm { .. } => Some(Deviation::MixedVerbEndings),
        Origin::Spelling
        | Origin::FewerDiacritics
        | Origin::MoreDiacritics
        | Origin::OtherLetters => Some(if has_same_letters(typed, text) {
            Deviation::MissingAccents
        } else {
            Deviation::SimplifiedByRules
        }),
    }
}

/// Returns the words from this one that only spaces separate. A punctuation mark
/// can follow the last one.
fn find_separate_words<'t>(sentence: &[Token<'t>], index: usize) -> Vec<&'t str> {
    let mut words = vec![];
    if is_joined(sentence, index) {
        return words;
    }
    for group in sentence[index..]
        .split(Token::is_space)
        .take(MAX_EXPRESSION_WORDS)
    {
        match group {
            [word] if word.kind == TokenKind::Word => words.push(word.text),
            [word, next, ..] if word.kind == TokenKind::Word && !next.is_word_or_hyphen() => {
                words.push(word.text);
                break;
            }
            _ => break,
        }
    }
    words
}

/// Tells whether the words of an expression have all the diacritics of the typed
/// ones.
fn has_typed_diacritics(typed: &[&str], words: &[String]) -> bool {
    let has_them =
        |(typed, word): (&&str, &String)| !has_diacritics(typed) || lacks_only_marks(typed, word);
    typed.iter().zip(words).all(has_them)
}

/// Tells whether a word has a capital that the start of the sentence does not
/// explain.
fn can_be_name(sentence: &[Token], index: usize) -> bool {
    let is_word = |token: &Token| token.kind == TokenKind::Word;
    let starts_sentence = !sentence[..index].iter().any(is_word);
    sentence[index].text.starts_with(char::is_uppercase) && !starts_sentence
}

/// Returns the word at this position with the words that hyphens join to it. An
/// elided word before them, such as "l'", is left out.
fn join_compound(sentence: &[Token], index: usize) -> String {
    let is_part = |token: &&Token| token.is_word_or_hyphen() && !token.text.ends_with(APOSTROPHES);
    let start = index - sentence[..index].iter().rev().take_while(is_part).count();
    let parts = sentence[start..].iter().take_while(is_part);
    parts.map(|token| token.text).collect()
}

/// Tells whether a hyphen joins a word to another.
fn is_joined(sentence: &[Token], index: usize) -> bool {
    let is_hyphen = |token: &Token| token.text == HYPHEN;
    sentence[..index].last().is_some_and(is_hyphen)
        || sentence.get(index + 1).is_some_and(is_hyphen)
}

/// Reads each text as it is, in the style of the typed word.
fn keep_all(typed: &str, texts: &[String]) -> Vec<Reading> {
    let read = |text: &String| keep(&copy_style(typed, text));
    texts.iter().map(read).collect()
}

/// Reads a text as it is.
fn keep(text: &str) -> Reading {
    keep_as(text, Origin::Kept)
}

fn keep_as(text: &str, origin: Origin) -> Reading {
    let parts = tokenize(text)
        .iter()
        .filter(|token| !token.is_space())
        .map(|token| Part::Text(normalize_word(token.text)))
        .collect();
    Reading {
        text: text.to_owned(),
        parts,
        origin,
        deviation: None,
    }
}

fn keep_verbatim(text: &str) -> Reading {
    Reading {
        text: text.to_owned(),
        parts: vec![Part::Verbatim],
        origin: Origin::Kept,
        deviation: None,
    }
}

fn keep_space(text: &str) -> Reading {
    Reading {
        text: text.to_owned(),
        parts: vec![],
        origin: Origin::Typed,
        deviation: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Model;
    use crate::model::tests::{build, build_with_english};
    use crate::pronunciation::tests::build_with_sounds;
    use crate::verb_forms::Mood;

    #[test]
    fn find_readings_lists_what_each_token_can_stand_for() {
        let words = [
            "passe",
            "passé",
            "donne",
            "donné",
            "homme",
            "peut-être",
            "où",
            "ou",
            "sale",
            "salé",
            "salle",
            "dis",
            "dix",
            "appartement",
        ];
        let model = build(&["Oui."], &words.map(|word| (word, 1.0)));
        let cases: [(&str, &[&str]); 12] = [
            ("passe", &["passe", "passé"]),
            ("passé", &["passé"]),
            ("donne", &["donne", "donné"]),
            ("sale", &["sale", "salle", "salé"]),
            ("dis", &["dis", "dix"]),
            ("apartement", &["appartement", "apartement"]),
            ("lome", &["l'homme", "lome"]),
            ("peutetre", &["peut-être", "peutetre"]),
            ("ou", &["ou", "où"]),
            ("où", &["où"]),
            ("_ou", &["_ou"]),
            ("12", &["12"]),
        ];

        for (typed, expected) in cases {
            let actual = find_texts(typed, typed, &model);

            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn find_readings_only_adds_the_marks_of_an_unknown_name() {
        let words = ["un", "hélène", "appartement"];
        let model = build(&["Un."], &words.map(|word| (word, 1.0)));
        let cases: [(&str, &str, &[&str]); 5] = [
            ("un Helene", "Helene", &["Hélène", "Helene"]),
            ("un Hélene", "Hélene", &["Hélène", "Hélene"]),
            ("un Apartement", "Apartement", &["Apartement"]),
            (
                "un apartement",
                "apartement",
                &["appartement", "apartement"],
            ),
            ("Apartement", "Apartement", &["Appartement", "Apartement"]),
        ];

        for (text, typed, expected) in cases {
            let actual = find_texts(text, typed, &model);

            assert_eq!(actual, expected, "{text}");
        }
    }

    #[test]
    fn find_readings_always_adds_the_diacritics_of_an_unknown_word() {
        let words = ["un", "prédictible", "âne"];
        let model = build(&["Un."], &words.map(|word| (word, 1.0)));
        let cases: [(&str, &str, &[&str]); 3] = [
            ("predictible", "predictible", &["prédictible"]),
            (
                "un Predictible",
                "Predictible",
                &["Prédictible", "Predictible"],
            ),
            ("lane", "lane", &["l'âne", "lane"]),
        ];

        for (text, typed, expected) in cases {
            let actual = find_texts(text, typed, &model);

            assert_eq!(actual, expected, "{text}");
        }
    }

    #[test]
    fn find_readings_recognizes_the_english_words() {
        let english = [("layer", 500), ("immediate", 250), ("un", 250)];
        let model = build_with_english(&["Un."], &[("un", 1.0), ("immédiate", 1.0)], &english);
        let cases = [
            ("layer", Origin::English { probability: 0.5 }),
            ("immediate", Origin::EnglishHomograph { probability: 0.25 }),
            ("dlayer", Origin::Kept),
            ("un", Origin::Typed),
        ];

        for (typed, expected) in cases {
            let readings = find_word_readings(typed, typed, &model);
            let actual = readings
                .last()
                .map(|reading| (&reading.text[..], reading.origin));

            assert_eq!(actual, Some((typed, expected)));
        }
    }

    #[test]
    fn find_readings_separates_an_elided_word_from_an_english_one() {
        let model = build_with_english(&["Un."], &[("un", 1.0)], &[("underscore", 100)]);
        let cases = [
            ("lunderscore", "lunderscore", "l'underscore"),
            ("Lunderscore", "Lunderscore", "L'underscore"),
            ("un Lunderscore", "Lunderscore", "Lunderscore"),
            ("junderscore", "junderscore", "junderscore"),
        ];

        for (text, typed, expected) in cases {
            let actual = find_texts(text, typed, &model);

            assert_eq!(actual, [expected], "{text}");
        }
    }

    #[test]
    fn find_readings_tells_a_known_word_from_one_with_other_letters() {
        let model = build(
            &["Oui."],
            &["sale", "salé", "salle"].map(|word| (word, 1.0)),
        );
        let cases = [
            (
                "sale",
                vec![Origin::Typed, Origin::OtherLetters, Origin::Spelling],
            ),
            ("salle", vec![Origin::Typed]),
        ];

        for (typed, expected) in cases {
            let readings = find_word_readings(typed, typed, &model);
            let actual: Vec<_> = readings.iter().map(|reading| reading.origin).collect();

            assert_eq!(actual, expected, "{typed}");
        }
    }

    #[test]
    fn find_readings_adds_diacritics_to_a_known_word_that_has_some() {
        let words = ["désole", "désolé", "une", "l'étalé", "létale"];
        let model = build(&["Une."], &words.map(|word| (word, 1.0)));
        let typed_only = |text: &str| vec![(text.to_owned(), Origin::Typed)];
        let cases = [
            (
                "désole",
                "désole",
                vec![
                    ("désole".to_owned(), Origin::Typed),
                    ("désolé".to_owned(), Origin::MoreDiacritics),
                ],
            ),
            ("désolé", "désolé", typed_only("désolé")),
            ("létale", "létale", typed_only("létale")),
            ("une Désole", "Désole", typed_only("Désole")),
        ];

        for (text, typed, expected) in cases {
            let actual = find_origins(text, typed, &model);

            assert_eq!(actual, expected, "{text}");
        }
    }

    #[test]
    fn find_readings_tells_the_texts_without_a_typed_diacritic() {
        let words = ["intéresse", "intéressé", "règles", "réglés"];
        let model = build(&["Oui."], &words.map(|word| (word, 1.0)));
        let cases = [
            (
                "interessé",
                [
                    ("intéresse", Origin::FewerDiacritics),
                    ("intéressé", Origin::Spelling),
                ],
            ),
            (
                "régles",
                [("règles", Origin::Spelling), ("réglés", Origin::Spelling)],
            ),
        ];

        for (typed, expected) in cases {
            let actual = find_origins(typed, typed, &model);

            let expected = expected.map(|(text, origin)| (text.to_owned(), origin));
            assert_eq!(actual, expected, "{typed}");
        }
    }

    #[test]
    fn find_readings_only_lists_the_possible_deviations() {
        let words = ["cote", "côté", "pomme", "régles", "règles", "réglés"];
        let model = build(&["Oui."], &words.map(|word| (word, 1.0)));
        let cases: [(&str, &str, &[&str]); 6] = [
            ("cote", "", &["cote", "côté"]),
            ("cote", "missing_accents = false", &["cote"]),
            ("pome", "", &["pomme", "pome"]),
            ("pome", "simplified_by_rules = false", &["pome"]),
            ("pome", "missing_accents = false", &["pomme", "pome"]),
            ("regles", "missing_accents = false", &["regles"]),
        ];

        for (typed, options, expected) in cases {
            let settings = parse_typing(options);

            let readings = find_possible_readings(typed, &model, &settings);

            let actual: Vec<_> = readings.iter().map(|reading| &reading.text).collect();
            assert_eq!(actual, expected, "{typed} {options}");
        }
    }

    #[test]
    fn find_readings_only_changes_the_ending_of_a_verb_when_it_can_be_mixed() {
        let model = build_with_sounds(&[
            ("m-m.an-@.ge-Z.r-R", None),
            ("j-Z.é-e", None),
            ("m-m.an-@.g-Z.é-e", Some(("manger", Mood::PastParticiple))),
            ("m-m.an-@.g-Z.er-e", Some(("manger", Mood::Infinitive))),
        ]);
        let ending = ("manger", Some(Deviation::MixedVerbEndings));
        let sound = ("mangé", Some(Deviation::WrittenBySound));
        let typed = ("manjé", None);
        let cases = [
            ("", vec![ending, sound, typed]),
            ("mixed_verb_endings = false", vec![sound, typed]),
            ("written_by_sound = false", vec![typed]),
        ];

        for (options, expected) in cases {
            let settings = parse_typing(options);

            let readings = find_possible_readings("manjé", &model, &settings);

            let actual: Vec<_> = readings
                .iter()
                .map(|r| (&r.text[..], r.deviation))
                .collect();
            assert_eq!(actual, expected, "{options}");
        }
    }

    #[test]
    fn find_readings_also_uses_the_sound_of_a_word_with_a_known_spelling() {
        let model = build_with_sounds(&[
            ("m-m.e-E.r-R", None),
            ("m-m.é-e.s-z.on-§", None),
            ("m-m.ai-E.s-z.on-§", None),
        ]);

        let readings = find_word_readings("la meson", "meson", &model);

        let actual: Vec<_> = readings
            .iter()
            .map(|r| (&r.text[..], r.deviation))
            .collect();
        let expected = [
            ("méson", Some(Deviation::MissingAccents)),
            ("maison", Some(Deviation::WrittenBySound)),
        ];
        assert_eq!(actual, expected);
        let Origin::Pronunciation { probability } = readings[1].origin else {
            panic!("{:?}", readings[1].origin);
        };
        assert!(probability <= SOUND_BESIDES_SPELLING_PROBABILITY);
    }

    #[test]
    fn find_readings_compares_the_endings_with_the_known_spellings() {
        let model = build_with_sounds(&[
            ("d-d.e-e.b-b", None),
            (
                "d-d.é-e.b-b.u-y.t-t.é-e",
                Some(("débuter", Mood::PastParticiple)),
            ),
            (
                "d-d.é-e.b-b.u-y.t-t.er-e",
                Some(("débuter", Mood::Infinitive)),
            ),
        ]);

        let readings = find_word_readings("il a debuté", "debuté", &model);

        let actual: Vec<_> = readings
            .iter()
            .map(|r| (&r.text[..], r.deviation))
            .collect();
        let expected = [
            ("débuté", Some(Deviation::MissingAccents)),
            ("débuter", Some(Deviation::MixedVerbEndings)),
        ];
        assert_eq!(actual, expected);
    }

    #[test]
    fn find_readings_gives_the_other_moods_of_a_known_verb() {
        let model = build_with_sounds(&[
            ("m-m.an-@.g-Z.é-e", Some(("manger", Mood::PastParticiple))),
            ("m-m.an-@.g-Z.er-e", Some(("manger", Mood::Infinitive))),
        ]);
        let ending = ("manger", Some(Deviation::MixedVerbEndings));
        let typed = ("mangé", None);

        for (options, expected) in [
            ("", vec![typed, ending]),
            ("written_by_sound = false", vec![typed, ending]),
            ("mixed_verb_endings = false", vec![typed]),
        ] {
            let settings = parse_typing(options);

            let readings = find_possible_readings("mangé", &model, &settings);

            let actual: Vec<_> = readings
                .iter()
                .map(|r| (&r.text[..], r.deviation))
                .collect();
            assert_eq!(actual, expected, "{options}");
        }
    }

    #[test]
    fn find_readings_gives_once_a_homophone_with_the_same_spelling() {
        let model = build_with_sounds(&[
            (
                "r-R.e-e.s-s.c-k.a-a.p-p.e-e.s-#",
                Some(("rescaper", Mood::Conjugated)),
            ),
            (
                "r-R.e-e.s-s.c-k.a-a.p-p.é-e.s-#",
                Some(("rescaper", Mood::PastParticiple)),
            ),
        ]);

        let readings = find_word_readings("rescapes", "rescapes", &model);

        let actual: Vec<_> = readings.iter().map(|reading| &reading.text).collect();
        assert_eq!(actual, ["rescapes", "rescapés"]);
    }

    #[test]
    fn find_readings_only_mixes_an_ending_that_is_typed() {
        let model = build_with_sounds(&[
            (
                "d-d.é-e.b-b.u-y.t-t.é-e",
                Some(("débuter", Mood::PastParticiple)),
            ),
            (
                "d-d.é-e.b-b.u-y.t-t.er-e",
                Some(("débuter", Mood::Infinitive)),
            ),
        ]);
        let settings = parse_typing("written_by_sound = false");

        for (typed, expected) in [
            ("debuté", vec!["débuté", "débuter"]),
            ("debute", vec!["débuté"]),
        ] {
            let readings = find_possible_readings(typed, &model, &settings);

            let actual: Vec<_> = readings.iter().map(|reading| &reading.text).collect();
            assert_eq!(actual, expected, "{typed}");
        }
    }

    #[test]
    fn find_readings_gives_the_deviation_of_each_text() {
        let words = ["cote", "côté", "cotte"];
        let model = build(&["Oui."], &words.map(|word| (word, 1.0)));

        let readings = find_word_readings("cote", "cote", &model);

        let actual: Vec<_> = readings
            .iter()
            .map(|r| (&r.text[..], r.deviation))
            .collect();
        let expected = [
            ("cote", None),
            ("cotte", Some(Deviation::SimplifiedByRules)),
            ("côté", Some(Deviation::MissingAccents)),
        ];
        assert_eq!(actual, expected);
    }

    #[test]
    fn find_readings_recognizes_the_longest_expression() {
        let words = [
            "deux",
            "sine",
            "qu'à",
            "à",
            "a priori",
            "à priori",
            "deus ex machina",
            "sine qua",
            "sine qua non",
            "fur et à mesure",
        ];
        let model = build(&["Oui."], &words.map(|word| (word, 1.0)));
        let cases = [
            ("un deus ex machina.", "deus", "deus"),
            ("sine qa non", "qa", "qua"),
            ("fur et a mesure", "a", "à"),
            ("A priori", "A", "A"),
            ("à priori", "à", "à"),
            ("a\npriori", "a", "a"),
        ];

        for (text, typed, expected) in cases {
            let actual = find_texts(text, typed, &model);

            assert_eq!(actual, [expected], "{text}");
        }
    }

    #[test]
    fn find_readings_ignores_an_expression_that_other_tokens_cut() {
        let words = ["deux", "deus ex", "deus ex machina"];
        let model = build(&["Oui."], &words.map(|word| (word, 1.0)));

        for text in [
            "deus, ex machina",
            "deus (ex machina)",
            "deus ex-machina",
            "non-deus ex",
        ] {
            let actual = find_texts(text, "deus", &model);

            assert_eq!(actual, ["deux", "deus"], "{text}");
        }
    }

    #[test]
    fn find_readings_keeps_a_foreign_compound_in_the_whole_text() {
        let model = build(&["Oui."], &[("dév", 1.0)]);
        let cases: [(&str, &[&str]); 4] = [
            ("_web-dev et web-dev", &["dev"]),
            ("_web-dev et l'web-dev.", &["dev"]),
            ("_web-dev et dev", &["dév"]),
            ("web-dev", &["dév"]),
        ];

        for (text, expected) in cases {
            let actual = find_texts(text, "dev", &model);

            assert_eq!(actual, expected, "{text}");
        }
    }

    #[test]
    fn find_readings_keeps_a_foreign_word_in_an_expression() {
        let model = build(&["Oui."], &[("persona non grata", 1.0)]);

        let actual = find_texts("_persona et persona non grata", "persona", &model);

        assert_eq!(actual, ["persona"]);
    }

    /// Returns the texts that a typed word of a text can stand for.
    fn find_texts(text: &str, typed: &str, model: &Model) -> Vec<String> {
        let readings = find_word_readings(text, typed, model);
        readings.into_iter().map(|reading| reading.text).collect()
    }

    fn find_origins(text: &str, typed: &str, model: &Model) -> Vec<(String, Origin)> {
        let readings = find_word_readings(text, typed, model);
        readings
            .into_iter()
            .map(|reading| (reading.text, reading.origin))
            .collect()
    }

    fn parse_typing(options: &str) -> Settings {
        Settings::parse(&format!("[typing]\n{options}")).unwrap()
    }

    /// Returns the readings of a word alone.
    fn find_possible_readings(typed: &str, model: &Model, settings: &Settings) -> Vec<Reading> {
        let mut readings = find_readings(
            &tokenize(typed),
            &model.dictionary(),
            &model.pronouncer(),
            settings,
        )
        .unwrap();
        readings.remove(0).readings
    }

    /// Returns the readings of a typed word of a text.
    fn find_word_readings(text: &str, typed: &str, model: &Model) -> Vec<Reading> {
        let readings = find_readings(
            &tokenize(text),
            &model.dictionary(),
            &model.pronouncer(),
            &Settings::default(),
        )
        .unwrap();
        let word = readings
            .into_iter()
            .find(|word| word.token.text == typed)
            .expect("the text holds the typed word");
        word.readings
    }
}
