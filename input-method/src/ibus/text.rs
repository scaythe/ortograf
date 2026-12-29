//! Writes the texts in the format of IBus.

use std::collections::HashMap;

use zbus::{Structure, Variant};

const UNDERLINE: u32 = 1;
const SINGLE_LINE: u32 = 1;

/// Fields that IBus expects in each structure, and that stay empty here.
pub type Attachments = HashMap<String, Variant<'static>>;

pub fn write_text(text: &str) -> Variant<'static> {
    write_with_attributes(text, Vec::new())
}

pub fn write_underlined_text(text: &str) -> Variant<'static> {
    let start = 0_u32;
    let end = count_letters(text);
    let underline = Structure::from((
        "IBusAttribute",
        Attachments::new(),
        UNDERLINE,
        SINGLE_LINE,
        start,
        end,
    ));
    write_with_attributes(text, vec![Variant::from(underline)])
}

fn write_with_attributes(text: &str, attributes: Vec<Variant<'static>>) -> Variant<'static> {
    let attributes = Structure::from(("IBusAttrList", Attachments::new(), attributes));
    Variant::from(Structure::from((
        "IBusText",
        Attachments::new(),
        text.to_owned(),
        Variant::from(attributes),
    )))
}

/// Counts the letters as IBus does, for the positions in a text.
pub fn count_letters(text: &str) -> u32 {
    u32::try_from(text.chars().count()).expect("a typed text is short")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_underlined_text_has_the_format_of_ibus() {
        let actual = write_underlined_text("été").value_signature().to_string();

        assert_eq!(actual, "(sa{sv}sv)");
    }
}
