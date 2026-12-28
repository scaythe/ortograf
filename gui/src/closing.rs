//! The shortcuts that close a window or a dialog.

use adw::prelude::*;
use gtk::glib::Propagation;

const CLOSE_SHORTCUTS: [&str; 2] = ["<Control>q", "<Control>w"];

pub fn set_window_close_shortcuts(application: &adw::Application) {
    application.set_accels_for_action("window.close", &CLOSE_SHORTCUTS);
}

/// The shortcuts of the application do nothing while a dialog is open, so the
/// dialog needs its own.
pub fn add_close_shortcuts(dialog: &adw::Dialog) {
    let close = gtk::CallbackAction::new(|dialog, _| {
        let dialog = dialog.downcast_ref::<adw::Dialog>();
        dialog.expect("the widget is the dialog").close();
        Propagation::Stop
    });
    let trigger = gtk::ShortcutTrigger::parse_string(&CLOSE_SHORTCUTS.join("|"));
    let controller = gtk::ShortcutController::new();
    controller.add_shortcut(gtk::Shortcut::new(trigger, Some(close)));
    dialog.add_controller(controller);
}
