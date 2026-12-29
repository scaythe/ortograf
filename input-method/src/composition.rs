//! A text while the user types it, with its cursor.

use std::mem;

const WORD_SEPARATOR: char = ' ';

#[derive(Debug, Default)]
pub struct Composition {
    before_cursor: String,
    after_cursor: String,
}

/// A place in the text, relative to the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    PreviousLetter,
    NextLetter,
    PreviousWord,
    NextWord,
    Start,
    End,
}

impl Composition {
    pub fn is_empty(&self) -> bool {
        self.before_cursor.is_empty() && self.after_cursor.is_empty()
    }

    pub fn text(&self) -> String {
        format!("{}{}", self.before_cursor, self.after_cursor)
    }

    pub fn before_cursor(&self) -> &str {
        &self.before_cursor
    }

    pub fn insert(&mut self, letter: char) {
        self.before_cursor.push(letter);
    }

    pub fn move_to(&mut self, place: Place) {
        let position = self.find_position(place);
        let text = self.text();
        let (before, after) = text.split_at(position);
        self.before_cursor = before.to_owned();
        self.after_cursor = after.to_owned();
    }

    /// Deletes the text between the cursor and a place.
    pub fn delete_to(&mut self, place: Place) {
        let position = self.find_position(place);
        let cursor = self.before_cursor.len();
        if position < cursor {
            self.before_cursor.truncate(position);
        } else {
            self.after_cursor.drain(..position - cursor);
        }
    }

    /// Returns the text, and starts a new one.
    pub fn take(&mut self) -> String {
        mem::take(self).text()
    }

    /// Returns the position of a place in the text, in bytes.
    fn find_position(&self, place: Place) -> usize {
        let cursor = self.before_cursor.len();
        match place {
            Place::PreviousLetter => {
                cursor - measure_letter(self.before_cursor.chars().next_back())
            }
            Place::NextLetter => cursor + measure_letter(self.after_cursor.chars().next()),
            Place::PreviousWord => find_last_word(&self.before_cursor),
            Place::NextWord => cursor + find_first_word_end(&self.after_cursor),
            Place::Start => 0,
            Place::End => cursor + self.after_cursor.len(),
        }
    }
}

fn measure_letter(letter: Option<char>) -> usize {
    letter.map_or(0, char::len_utf8)
}

/// Returns the position of the start of the last word.
fn find_last_word(text: &str) -> usize {
    let words = text.trim_end_matches(WORD_SEPARATOR);
    words.rfind(WORD_SEPARATOR).map_or(0, |space| space + 1)
}

/// Returns the position of the end of the first word.
fn find_first_word_end(text: &str) -> usize {
    let words = text.trim_start_matches(WORD_SEPARATOR);
    let length = words.find(WORD_SEPARATOR).unwrap_or(words.len());
    text.len() - words.len() + length
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_adds_the_letter_before_the_cursor() {
        let mut composition = build("l|t");

        composition.insert('é');

        assert_eq!(show(&composition), "lé|t");
    }

    /// Builds a text whose cursor is at the "|".
    fn build(text: &str) -> Composition {
        let (before, after) = text.split_once('|').unwrap();
        Composition {
            before_cursor: before.to_owned(),
            after_cursor: after.to_owned(),
        }
    }

    fn show(composition: &Composition) -> String {
        format!("{}|{}", composition.before_cursor, composition.after_cursor)
    }

    #[test]
    fn move_to_finds_the_places() {
        for (text, place, expected) in [
            ("l'é|té", Place::PreviousLetter, "l'|été"),
            ("l'|été", Place::NextLetter, "l'é|té"),
            ("|été", Place::PreviousLetter, "|été"),
            ("été|", Place::NextLetter, "été|"),
            ("un bel  |été", Place::PreviousWord, "un |bel  été"),
            ("un|", Place::PreviousWord, "|un"),
            ("un|  bel été", Place::NextWord, "un  bel| été"),
            ("un bel |été", Place::NextWord, "un bel été|"),
            ("un bel| été", Place::Start, "|un bel été"),
            ("un bel| été", Place::End, "un bel été|"),
        ] {
            let mut composition = build(text);

            composition.move_to(place);

            assert_eq!(show(&composition), expected);
        }
    }

    #[test]
    fn delete_to_removes_the_text_up_to_the_place() {
        for (text, place, expected) in [
            ("l'é|té", Place::PreviousLetter, "l'|té"),
            ("l'|été", Place::NextLetter, "l'|té"),
            ("|été", Place::PreviousLetter, "|été"),
            ("un bel |été", Place::PreviousWord, "un |été"),
            ("un| bel été", Place::NextWord, "un| été"),
        ] {
            let mut composition = build(text);

            composition.delete_to(place);

            assert_eq!(show(&composition), expected);
        }
    }

    #[test]
    fn take_returns_the_text_and_starts_a_new_one() {
        let mut composition = build("un| été");

        let actual = composition.take();

        assert_eq!(actual, "un été");
        assert!(composition.is_empty());
    }
}
