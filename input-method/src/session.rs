//! What the input method does with the keys, whatever the system.

use std::sync::Mutex;

use anyhow::Result;
use ortograf::corrector::Corrector;
use ortograf::output::Format;

use crate::composition::{Composition, Place};

/// What a key does to the typed text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Type(char),
    Move(Place),
    Delete(Place),
    InsertCorrected,
    InsertTyped,
    ChangeFormat,
    /// Keeps the key from the application, where it would move the cursor away
    /// from the typed text.
    DoNothing,
}

#[derive(Default)]
pub struct Session {
    composition: Composition,
    /// The format of the corrected text.
    pub format: Format,
    /// Opened at the first correction. The mutex lets several threads share the
    /// session, which the model alone does not allow.
    corrector: Mutex<Option<Corrector>>,
}

impl Session {
    pub fn composition(&self) -> &Composition {
        &self.composition
    }

    /// Reads the model and the settings again at the next correction.
    pub fn forget_corrector(&mut self) {
        self.corrector = Mutex::default();
    }

    /// Applies an action, and returns the text to insert in the application, if
    /// any.
    pub fn apply(&mut self, action: Action) -> Option<String> {
        match action {
            Action::Type(letter) => self.composition.insert(letter),
            Action::Move(place) => self.composition.move_to(place),
            Action::Delete(place) => self.composition.delete_to(place),
            Action::InsertCorrected => return Some(self.take_corrected()),
            Action::InsertTyped => return Some(self.composition.take()),
            Action::ChangeFormat => self.format = self.format.next(),
            Action::DoNothing => {}
        }
        None
    }

    /// Returns the typed text itself when it cannot be corrected, so that it is
    /// not lost.
    fn take_corrected(&mut self) -> String {
        let corrected = self.correct();
        let typed = self.composition.take();
        corrected.unwrap_or(typed)
    }

    /// Returns the correction of the typed text, in the chosen format.
    pub fn correct(&self) -> Result<String> {
        let mut opened = self.corrector.lock().expect("no correction panics");
        let corrector = match opened.take() {
            Some(corrector) => corrector,
            None => Corrector::open()?,
        };
        let corrected = opened
            .insert(corrector)
            .correct(&self.composition.text(), self.format)?;
        // HTML ends with a line break, which would send the text in a terminal.
        Ok(corrected.trim_end_matches('\n').to_owned())
    }
}
