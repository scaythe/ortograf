//! Reads the keys that IBus sends.

use xkeysym::Keysym;

use crate::composition::Place;
use crate::session::Action;

const CONTROL: u32 = 1 << 2;
const ALT: u32 = 1 << 3;
/// The Super key has one of these two, depending on the application.
const SUPER: u32 = 1 << 6 | 1 << 26;
const RELEASED: u32 = 1 << 30;

/// Returns what a key does to the typed text. `None` is a key for the
/// application.
pub fn read_key(event: KeyEvent, is_composing: bool) -> Option<Action> {
    if event.has(RELEASED | ALT | SUPER) {
        return None;
    }
    if is_composing && let Some(action) = read_command(event) {
        return Some(action);
    }
    if event.has(CONTROL) {
        return None;
    }
    read_letter(event)
}

fn read_command(event: KeyEvent) -> Option<Action> {
    let (previous, next) = if event.has(CONTROL) {
        (Place::PreviousWord, Place::NextWord)
    } else {
        (Place::PreviousLetter, Place::NextLetter)
    };
    Some(match Keysym::new(event.symbol) {
        Keysym::Return | Keysym::KP_Enter => Action::InsertCorrected,
        Keysym::Escape => Action::InsertTyped,
        Keysym::BackSpace => Action::Delete(previous),
        Keysym::Delete => Action::Delete(next),
        Keysym::Left => Action::Move(previous),
        Keysym::Right => Action::Move(next),
        Keysym::Home => Action::Move(Place::Start),
        Keysym::End => Action::Move(Place::End),
        Keysym::Tab => Action::ChangeFormat,
        Keysym::ISO_Left_Tab | Keysym::Up | Keysym::Down | Keysym::Page_Up | Keysym::Page_Down => {
            Action::DoNothing
        }
        _ => return None,
    })
}

fn read_letter(event: KeyEvent) -> Option<Action> {
    let letter = Keysym::new(event.symbol).key_char()?;
    (!letter.is_control()).then_some(Action::Type(letter))
}

/// A key, as IBus describes it.
#[derive(Debug, Clone, Copy)]
pub struct KeyEvent {
    pub symbol: u32,
    /// The held modifiers, and whether the key is released.
    pub state: u32,
}

impl KeyEvent {
    fn has(self, modifiers: u32) -> bool {
        self.state & modifiers != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_key_types_the_letters() {
        for (symbol, expected) in [
            (Keysym::a, 'a'),
            (Keysym::space, ' '),
            (Keysym::eacute, 'é'),
            (Keysym::oe, 'œ'),
            (Keysym::from_char('’'), '’'),
        ] {
            let actual = read(symbol, 0, false);

            assert_eq!(actual, Some(Action::Type(expected)));
        }
    }

    fn read(symbol: Keysym, state: u32, is_composing: bool) -> Option<Action> {
        let symbol = symbol.raw();
        read_key(KeyEvent { symbol, state }, is_composing)
    }

    #[test]
    fn read_key_edits_the_typed_text() {
        for (symbol, state, expected) in [
            (Keysym::Return, 0, Action::InsertCorrected),
            (Keysym::Escape, 0, Action::InsertTyped),
            (Keysym::Left, 0, Action::Move(Place::PreviousLetter)),
            (Keysym::Left, CONTROL, Action::Move(Place::PreviousWord)),
            (Keysym::Delete, CONTROL, Action::Delete(Place::NextWord)),
            (Keysym::Tab, 0, Action::ChangeFormat),
            (Keysym::Up, 0, Action::DoNothing),
        ] {
            let actual = read(symbol, state, true);

            assert_eq!(actual, Some(expected));
        }
    }

    #[test]
    fn read_key_leaves_the_commands_to_the_application_without_a_typed_text() {
        for symbol in [Keysym::Return, Keysym::BackSpace, Keysym::Left, Keysym::Tab] {
            let actual = read(symbol, 0, false);

            assert_eq!(actual, None);
        }
    }

    #[test]
    fn read_key_leaves_the_shortcuts_to_the_application() {
        for state in [CONTROL, ALT, SUPER, RELEASED] {
            let actual = read(Keysym::c, state, true);

            assert_eq!(actual, None);
        }
    }

    #[test]
    fn read_key_leaves_the_modifiers_to_the_application() {
        for symbol in [Keysym::Shift_L, Keysym::Control_L, Keysym::ISO_Level3_Shift] {
            let actual = read(symbol, 0, true);

            assert_eq!(actual, None);
        }
    }
}
