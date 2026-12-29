//! The window where a text is typed next to its correction.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use anyhow::{Error, Result};
use gtk::gdk::ModifierType;
use gtk::gio::ActionEntry;
use gtk::glib;
use ortograf::corrector::Corrector;
use ortograf::output::Format;

use crate::about::show_about;
use crate::closing::add_close_shortcuts;
use crate::keyboard::VirtualKeyboard;

pub const INSERT_SHORTCUT: &str = "<Control>Return";
pub const COPY_SHORTCUT: &str = "<Control><Shift>Return";
const FORMATS: [(Format, &str); 3] = [
    (Format::Markdown, "Markdown"),
    (Format::Html, "HTML"),
    (Format::Text, "Plain text"),
];
const WINDOW_WIDTH: i32 = 900;
const PASTE_BLOCKING_MODIFIERS: ModifierType = ModifierType::SHIFT_MASK
    .union(ModifierType::CONTROL_MASK)
    .union(ModifierType::ALT_MASK)
    .union(ModifierType::SUPER_MASK);
const RELEASE_CHECK_INTERVAL: Duration = Duration::from_millis(10);
/// Time for the application used before to get the focus back.
const FOCUS_DELAY: Duration = Duration::from_millis(300);
/// Time for the other programs to read the clipboard, which this one holds.
const CLIPBOARD_DELAY: Duration = Duration::from_secs(1);

pub struct Editor {
    window: adw::ApplicationWindow,
    formats: gtk::DropDown,
    typed: gtk::TextView,
    corrected: gtk::TextView,
    corrector: Corrector,
    is_correction_planned: Cell<bool>,
    is_action_running: Cell<bool>,
}

impl Editor {
    pub fn open(application: &adw::Application, corrector: Corrector) {
        let editor = Rc::new(Self::build(application, corrector));
        editor.connect_actions();
        editor.connect_changes();
        editor.window.present();
        editor.typed.grab_focus();
    }

    fn build(application: &adw::Application, corrector: Corrector) -> Self {
        let formats = gtk::DropDown::from_strings(&FORMATS.map(|(_, name)| name));
        let typed = build_text_view();
        let corrected = build_text_view();
        corrected.set_editable(false);
        corrected.set_cursor_visible(false);

        let content = adw::ToolbarView::builder()
            .content(&build_panes(&typed, &corrected))
            .build();
        content.add_top_bar(&build_header(&formats));
        let window = adw::ApplicationWindow::builder()
            .application(application)
            .title("ortograf")
            .default_width(WINDOW_WIDTH)
            .default_height(400)
            .content(&content)
            .build();

        Self {
            window,
            formats,
            typed,
            corrected,
            corrector,
            is_correction_planned: Cell::new(false),
            is_action_running: Cell::new(false),
        }
    }

    fn connect_actions(self: &Rc<Self>) {
        let editor = self.clone();
        let copy = ActionEntry::builder("copy")
            .activate(move |_, _, _| {
                let editor = editor.clone();
                glib::spawn_future_local(async move { editor.copy().await });
            })
            .build();
        let editor = self.clone();
        let insert = ActionEntry::builder("insert")
            .activate(move |_, _, _| {
                let editor = editor.clone();
                glib::spawn_future_local(async move { editor.insert().await });
            })
            .build();
        let about = ActionEntry::builder("about")
            .activate(|window, _, _| show_about(window))
            .build();
        self.window.add_action_entries([copy, insert, about]);
    }

    fn connect_changes(self: &Rc<Self>) {
        let editor = self.clone();
        self.typed
            .buffer()
            .connect_changed(move |_| editor.plan_correction());
        let editor = self.clone();
        self.formats
            .connect_selected_notify(move |_| editor.plan_correction());
    }

    /// Corrects the text once the window has handled the keys already typed, so
    /// that the correction of a long text does not delay them.
    fn plan_correction(self: &Rc<Self>) {
        if self.is_correction_planned.replace(true) {
            return;
        }
        let editor = self.clone();
        glib::idle_add_local_once(move || {
            editor.is_correction_planned.set(false);
            editor.show_correction();
        });
    }

    fn show_correction(&self) {
        let text = match self.correct() {
            Ok(text) => text,
            Err(error) => format!("The text cannot be corrected: {error:#}"),
        };
        self.corrected.buffer().set_text(&text);
        self.follow_typing();
    }

    /// Scrolls to the end of the correction while the end of the text is typed.
    fn follow_typing(&self) {
        let typed = self.typed.buffer();
        if typed.cursor_position() == typed.char_count() {
            self.corrected
                .scroll_mark_onscreen(&self.corrected.buffer().get_insert());
        }
    }

    fn correct(&self) -> Result<String> {
        let typed = self.typed.buffer();
        let (start, end) = typed.bounds();
        self.corrector
            .correct(&typed.text(&start, &end, false), self.read_format())
    }

    fn read_format(&self) -> Format {
        let (format, _) = FORMATS[self.formats.selected() as usize];
        format
    }

    /// Copies the corrected text, then closes the window.
    async fn copy(&self) {
        self.close_after(async { self.fill_clipboard() }, "The text cannot be copied")
            .await;
    }

    /// Pastes the corrected text in the application used before, then closes the
    /// window.
    async fn insert(&self) {
        self.close_after(
            self.paste_in_previous_application(),
            "The text cannot be inserted",
        )
        .await;
    }

    /// Runs an action on the corrected text, then closes the window. Does nothing
    /// while another action runs, because a repeated shortcut would otherwise
    /// insert the text several times.
    async fn close_after(&self, action: impl Future<Output = Result<()>>, error_title: &str) {
        if self.is_action_running.replace(true) {
            return;
        }
        match action.await {
            Ok(()) => self.close().await,
            Err(error) => self.report_failed_action(error_title, &error),
        }
    }

    /// Shows the error on the window, where the user can try again.
    fn report_failed_action(&self, error_title: &str, error: &Error) {
        self.is_action_running.set(false);
        self.window.present();
        self.show_error(error_title, error);
    }

    async fn paste_in_previous_application(&self) -> Result<()> {
        self.fill_clipboard()?;
        let keyboard = VirtualKeyboard::connect(&self.window).await?;
        self.wait_for_released_modifiers().await;
        self.window.set_visible(false);
        glib::timeout_future(FOCUS_DELAY).await;
        keyboard.paste().await?;
        keyboard.disconnect().await
    }

    /// Waits until the user releases Ctrl, for example, which would otherwise
    /// apply to the keys that the program presses.
    async fn wait_for_released_modifiers(&self) {
        while self.is_modifier_held() {
            glib::timeout_future(RELEASE_CHECK_INTERVAL).await;
        }
    }

    fn is_modifier_held(&self) -> bool {
        let seat = self.typed.display().default_seat();
        let keyboard = seat.and_then(|seat| seat.keyboard());
        keyboard.is_some_and(|keyboard| {
            keyboard
                .modifier_state()
                .intersects(PASTE_BLOCKING_MODIFIERS)
        })
    }

    fn fill_clipboard(&self) -> Result<()> {
        self.window.clipboard().set_text(&self.correct()?);
        Ok(())
    }

    async fn close(&self) {
        self.window.set_visible(false);
        glib::timeout_future(CLIPBOARD_DELAY).await;
        // Unlike "close", this also works on a hidden window.
        self.window.destroy();
    }

    fn show_error(&self, title: &str, error: &Error) {
        let dialog = adw::AlertDialog::new(Some(title), Some(&format!("{error:#}")));
        dialog.add_response("close", "Close");
        add_close_shortcuts(dialog.upcast_ref());
        dialog.present(Some(&self.window));
    }
}

fn build_text_view() -> gtk::TextView {
    gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .top_margin(12)
        .bottom_margin(12)
        .left_margin(12)
        .right_margin(12)
        .build()
}

fn build_panes(typed: &gtk::TextView, corrected: &gtk::TextView) -> gtk::Paned {
    gtk::Paned::builder()
        .start_child(&build_scrolled(typed))
        .end_child(&build_scrolled(corrected))
        .position(WINDOW_WIDTH / 2)
        .build()
}

fn build_scrolled(view: &gtk::TextView) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder().child(view).build()
}

fn build_header(formats: &gtk::DropDown) -> adw::HeaderBar {
    let copy = gtk::Button::builder()
        .label("Copy")
        .tooltip_text(format!(
            "Copy and close ({})",
            describe_shortcut(COPY_SHORTCUT)
        ))
        .action_name("win.copy")
        .build();
    let insert = gtk::Button::builder()
        .label("Insert")
        .tooltip_text(format!(
            "Insert in the previous application and close ({})",
            describe_shortcut(INSERT_SHORTCUT)
        ))
        .action_name("win.insert")
        .css_classes(["suggested-action"])
        .build();
    let about = gtk::Button::builder()
        .icon_name("help-about-symbolic")
        .tooltip_text("About ortograf")
        .action_name("win.about")
        .build();
    let header = adw::HeaderBar::new();
    header.pack_start(formats);
    header.pack_end(&about);
    header.pack_end(&insert);
    header.pack_end(&copy);
    header
}

/// Writes a shortcut with the names of its keys, such as "Ctrl+Return".
fn describe_shortcut(shortcut: &str) -> glib::GString {
    let (key, modifiers) = gtk::accelerator_parse(shortcut).expect("the shortcut is valid");
    gtk::accelerator_get_label(key, modifiers)
}
