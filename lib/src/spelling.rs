//! Finds the words that a simplified spelling can stand for.

use anyhow::Result;

use crate::dictionary::Dictionary;
use crate::elision::{ELIDED_WORDS, elide_before};
use crate::simplify::SimplifiedForm;

/// Returns the words and the compounds with the simplified form of this word,
/// alone or after an elided word.
pub fn find_by_spelling(word: &str, dictionary: &Dictionary) -> Result<Vec<String>> {
    let form = SimplifiedForm::of(word);
    let mut texts = find_by_form(&form, dictionary)?;
    for elided in ELIDED_WORDS {
        texts.extend(find_elided_texts(&form, elided, dictionary)?);
    }
    Ok(texts)
}

/// Returns the texts that start with this elided word.
fn find_elided_texts(
    form: &SimplifiedForm,
    elided: &str,
    dictionary: &Dictionary,
) -> Result<Vec<String>> {
    let Some(rest) = form.strip_elided(elided) else {
        return Ok(vec![]);
    };
    let words = find_by_form(&rest, dictionary)?;
    Ok(words
        .iter()
        .filter_map(|word| elide_before(elided, word))
        .collect())
}

fn find_by_form(form: &SimplifiedForm, dictionary: &Dictionary) -> Result<Vec<String>> {
    let mut texts = dictionary.find_words(form)?;
    texts.extend(dictionary.find_compounds(form)?);
    Ok(texts)
}
