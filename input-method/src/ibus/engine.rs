//! Receives the keys, and shows the typed text and its correction.

use zbus::object_server::SignalEmitter;
use zbus::{Variant, fdo, interface};

use super::keys::{KeyEvent, read_key};
use super::menu::{read_choice, write_items, write_menu};
use super::text::{count_letters, write_text, write_underlined_text};
use crate::session::{Action, Session};

/// The purposes of a text field, as IBus numbers them.
const PASSWORD: u32 = 8;
const PIN: u32 = 9;
/// Removes the typed text from the application when the field loses the focus.
const CLEAR_TYPED_TEXT: u32 = 0;

#[derive(Default)]
pub struct Engine {
    session: Session,
    /// Whether what is typed in the field that has the focus must not be shown.
    is_secret: bool,
}

// The keys must be handled in the order in which they are typed.
#[interface(name = "org.freedesktop.IBus.Engine", spawn = false)]
impl Engine {
    /// Returns whether the key is for the input method.
    async fn process_key_event(
        &mut self,
        symbol: u32,
        _code: u32,
        state: u32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<bool> {
        if self.is_secret {
            return Ok(false);
        }
        let is_composing = !self.session.composition().is_empty();
        let Some(action) = read_key(KeyEvent { symbol, state }, is_composing) else {
            return Ok(false);
        };
        self.work_around_lost_menu(&emitter).await?;
        let inserted = self.session.apply(action);
        self.show(&emitter).await?;
        if action == Action::ChangeFormat {
            self.show_format(&emitter).await?;
        }
        if let Some(text) = inserted {
            Self::commit_text(&emitter, write_text(&text)).await?;
        }
        Ok(true)
    }

    async fn enable(&mut self) {
        self.session.forget_corrector();
    }

    async fn focus_in(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        self.register_menu(&emitter).await?;
        Ok(self.show(&emitter).await?)
    }

    /// Shows the typed text again, because the application removes it when the
    /// user moves the cursor with the mouse.
    async fn reset(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        Ok(self.show(&emitter).await?)
    }

    /// Receives each choice of the menu that changes.
    async fn property_activate(
        &mut self,
        key: &str,
        state: u32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        let Some(format) = read_choice(key, state) else {
            return Ok(());
        };
        self.session.format = format;
        self.show_format(&emitter).await?;
        Ok(self.show(&emitter).await?)
    }

    #[zbus(property)]
    async fn set_content_type(
        &mut self,
        content_type: (u32, u32),
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::Result<()> {
        let (purpose, _hints) = content_type;
        self.is_secret = matches!(purpose, PASSWORD | PIN);
        self.show(&emitter).await
    }

    #[zbus(signal)]
    async fn register_properties(
        emitter: &SignalEmitter<'_>,
        menu: Variant<'_>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn update_property(emitter: &SignalEmitter<'_>, item: Variant<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn commit_text(emitter: &SignalEmitter<'_>, text: Variant<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn update_preedit_text(
        emitter: &SignalEmitter<'_>,
        text: Variant<'_>,
        cursor: u32,
        is_visible: bool,
        mode: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn update_auxiliary_text(
        emitter: &SignalEmitter<'_>,
        text: Variant<'_>,
        is_visible: bool,
    ) -> zbus::Result<()>;
}

impl Engine {
    async fn register_menu(&self, emitter: &SignalEmitter<'_>) -> zbus::Result<()> {
        Self::register_properties(emitter, write_menu(self.session.format)).await
    }

    /// Changes the menu, because GNOME only reads the first one that the engine
    /// registers.
    async fn show_format(&self, emitter: &SignalEmitter<'_>) -> zbus::Result<()> {
        for item in write_items(self.session.format) {
            Self::update_property(emitter, item).await?;
        }
        Ok(())
    }

    /// Shows the typed text in the application, and its correction next to it.
    async fn show(&self, emitter: &SignalEmitter<'_>) -> zbus::Result<()> {
        let composition = self.session.composition();
        if composition.is_empty() || self.is_secret {
            return Self::hide(emitter).await;
        }
        let typed = write_underlined_text(&composition.text());
        let cursor = count_letters(composition.before_cursor());
        let corrected = write_text(&self.describe_correction());
        Self::update_preedit_text(emitter, typed, cursor, true, CLEAR_TYPED_TEXT).await?;
        Self::update_auxiliary_text(emitter, corrected, true).await
    }

    async fn hide(emitter: &SignalEmitter<'_>) -> zbus::Result<()> {
        Self::update_preedit_text(emitter, write_text(""), 0, false, CLEAR_TYPED_TEXT).await?;
        Self::update_auxiliary_text(emitter, write_text(""), false).await
    }

    /// Returns the corrected text, or the reason why there is none.
    fn describe_correction(&self) -> String {
        self.session
            .correct()
            .unwrap_or_else(|error| format!("{error:#}"))
    }
}

/// Workarounds for the defects of other programs. Each one can be removed, with
/// its call, once the defect is corrected.
impl Engine {
    /// Defect of GNOME Shell, seen in version 51.2: the menu of the formats is
    /// sometimes missing after the user selects the input method.
    ///
    /// GNOME Shell keeps the menu that it receives for the current input source.
    /// It can receive the menu of ortograf before the message that the source has
    /// changed, and it then keeps this menu for the previous source. The
    /// function `_engineChanged` of its `js/misc/ibusManager.js` shows this.
    ///
    /// The workaround sends the menu again with the first letter of each text,
    /// long after the change. GNOME Shell ignores a menu that it already has.
    async fn work_around_lost_menu(&self, emitter: &SignalEmitter<'_>) -> zbus::Result<()> {
        if !self.session.composition().is_empty() {
            return Ok(());
        }
        self.register_menu(emitter).await
    }
}
