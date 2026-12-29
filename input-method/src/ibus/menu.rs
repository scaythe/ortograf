//! The menu that chooses the format of the inserted text.

use ortograf::output::Format;
use zbus::{Structure, Variant};

use super::text::{Attachments, write_text};

/// The types of the items, as IBus numbers them.
const RADIO: u32 = 2;
const SUBMENU: u32 = 3;
const UNCHECKED: u32 = 0;
const CHECKED: u32 = 1;

struct Item {
    key: &'static str,
    kind: u32,
    label: String,
    state: u32,
    children: Vec<Variant<'static>>,
}

/// Writes the menu in the format of IBus.
pub fn write_menu(chosen: Format) -> Variant<'static> {
    write_list(vec![write_submenu(chosen)])
}

/// Writes each item of the menu, because an update of the submenu does not update
/// its choices.
pub fn write_items(chosen: Format) -> Vec<Variant<'static>> {
    let mut items = write_choices(chosen);
    items.push(write_submenu(chosen));
    items
}

fn write_submenu(chosen: Format) -> Variant<'static> {
    write_item(Item {
        key: "Format",
        kind: SUBMENU,
        label: format!("Format: {}", chosen.name()),
        state: UNCHECKED,
        children: write_choices(chosen),
    })
}

fn write_choices(chosen: Format) -> Vec<Variant<'static>> {
    let write = |format| write_choice(format, format == chosen);
    Format::ALL.into_iter().map(write).collect()
}

fn write_choice(format: Format, is_chosen: bool) -> Variant<'static> {
    write_item(Item {
        key: format.name(),
        kind: RADIO,
        label: format.name().to_owned(),
        state: if is_chosen { CHECKED } else { UNCHECKED },
        children: Vec::new(),
    })
}

fn write_item(item: Item) -> Variant<'static> {
    let icon = String::new();
    let tooltip = write_text("");
    let symbol = write_text("");
    let is_enabled = true;
    let is_visible = true;
    Variant::from(Structure::from((
        "IBusProperty",
        Attachments::new(),
        item.key,
        item.kind,
        write_text(&item.label),
        icon,
        tooltip,
        is_enabled,
        is_visible,
        item.state,
        write_list(item.children),
        symbol,
    )))
}

fn write_list(items: Vec<Variant<'static>>) -> Variant<'static> {
    Variant::from(Structure::from(("IBusPropList", Attachments::new(), items)))
}

/// Returns the format that the user chooses. The system also tells which
/// choices are not chosen any more.
pub fn read_choice(key: &str, state: u32) -> Option<Format> {
    if state != CHECKED {
        return None;
    }
    Format::ALL.into_iter().find(|format| format.name() == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_choice_has_the_format_of_ibus() {
        let actual = write_choice(Format::Html, true)
            .value_signature()
            .to_string();

        assert_eq!(actual, "(sa{sv}suvsvbbuvv)");
    }

    #[test]
    fn read_choice_finds_the_chosen_format() {
        let actual = read_choice("HTML", CHECKED);

        assert_eq!(actual, Some(Format::Html));
    }

    #[test]
    fn read_choice_ignores_the_choices_that_are_not_chosen_any_more() {
        let actual = read_choice("HTML", UNCHECKED);

        assert_eq!(actual, None);
    }
}
