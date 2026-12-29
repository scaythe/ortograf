//! The ways to type a word other than its standard spelling, which the settings
//! describe.

use serde::Deserialize;

use crate::simplify::{has_same_letters, lacks_only_marks, lacks_typed_diacritics};

/// What a typed word changes in the standard spelling, on purpose or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deviation {
    /// It has the same letters, but other diacritics, apostrophes or hyphens.
    MissingAccents,
    /// It lacks the letters that the rules of the simplified spelling remove, or
    /// replaces them.
    SimplifiedByRules,
    /// It only sounds the same.
    WrittenBySound,
    /// It only sounds the same, and has the ending of another form of the same
    /// verb.
    MixedVerbEndings,
}

impl Deviation {
    /// Returns the name of the deviation in the settings.
    pub fn name(self) -> &'static str {
        match self {
            Self::MissingAccents => "missing_accents",
            Self::SimplifiedByRules => "simplified_by_rules",
            Self::WrittenBySound => "written_by_sound",
            Self::MixedVerbEndings => "mixed_verb_endings",
        }
    }
}

/// The deviations that a typed text can have.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PossibleDeviations {
    pub missing_accents: bool,
    pub simplified_by_rules: bool,
    pub written_by_sound: bool,
    pub mixed_verb_endings: bool,
}

impl Default for PossibleDeviations {
    fn default() -> Self {
        Self {
            missing_accents: true,
            simplified_by_rules: true,
            written_by_sound: true,
            mixed_verb_endings: true,
        }
    }
}

impl PossibleDeviations {
    /// Leaves out the texts that a typed word cannot stand for, among those with
    /// its simplified spelling. When no accent can be missing, the ones that leave
    /// no choice are still added.
    pub fn filter_spellings(&self, typed: &str, mut texts: Vec<String>) -> Vec<String> {
        if !self.simplified_by_rules {
            texts.retain(|text| has_same_letters(typed, text));
        }
        if self.missing_accents {
            return texts;
        }
        let is_certain = |text: &&String| has_certain_diacritics(typed, text, &texts);
        texts.iter().filter(is_certain).cloned().collect()
    }
}

/// Tells whether all the texts with the same letters have the diacritics of this
/// one, as those of "débute" and "débuté" do for "débute". The texts without a
/// diacritic of the typed word only count when there is no other one.
fn has_certain_diacritics(typed: &str, text: &str, texts: &[String]) -> bool {
    let is_complete = |text: &str| !lacks_typed_diacritics(typed, text);
    let same_letters = texts.iter().filter(|other| has_same_letters(text, other));
    let (complete, incomplete): (Vec<_>, Vec<_>) =
        same_letters.partition(|other| is_complete(other));
    if complete.is_empty() {
        return incomplete.iter().all(|other| lacks_only_marks(text, other));
    }
    is_complete(text) && complete.iter().all(|other| lacks_only_marks(text, other))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn name_is_the_key_of_the_deviation_in_the_settings() {
        for (deviation, expected) in [
            (Deviation::MissingAccents, [false, true, true, true]),
            (Deviation::SimplifiedByRules, [true, false, true, true]),
            (Deviation::WrittenBySound, [true, true, false, true]),
            (Deviation::MixedVerbEndings, [true, true, true, false]),
        ] {
            let content = format!("[typing]\n{} = false", deviation.name());

            let settings = Settings::parse(&content).unwrap();

            let possible = settings.possible_deviations();
            let actual = [
                possible.missing_accents,
                possible.simplified_by_rules,
                possible.written_by_sound,
                possible.mixed_verb_endings,
            ];
            assert_eq!(actual, expected, "{deviation:?}");
        }
    }

    #[test]
    fn filter_spellings_without_missing_accents_keeps_the_certain_ones() {
        let possible = PossibleDeviations {
            missing_accents: false,
            ..PossibleDeviations::default()
        };
        let cases: [(&str, &[&str], &[&str]); 8] = [
            ("deja", &["déjà"], &["déjà"]),
            ("debute", &["débute", "débuté"], &["débute"]),
            ("cote", &["cote", "coté", "côte", "côté"], &["cote"]),
            ("regles", &["règles", "réglés"], &[]),
            ("interessé", &["intéresse", "intéressé"], &["intéressé"]),
            ("chapître", &["chapitre"], &["chapitre"]),
            // The texts with other letters are apart.
            ("sale", &["sale", "salé", "salle"], &["sale", "salle"]),
            ("xyzzy", &[], &[]),
        ];

        for (typed, texts, expected) in cases {
            let actual = possible.filter_spellings(typed, write_texts(texts));

            assert_eq!(actual, expected, "{typed}");
        }
    }

    #[test]
    fn filter_spellings_without_the_rules_keeps_the_typed_letters() {
        let possible = PossibleDeviations {
            simplified_by_rules: false,
            ..PossibleDeviations::default()
        };

        let actual = possible.filter_spellings("sale", write_texts(&["sale", "salé", "salle"]));

        assert_eq!(actual, ["sale", "salé"]);
    }

    fn write_texts(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| text.to_string()).collect()
    }
}
