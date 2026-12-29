//! The dialog that presents the program.

use adw::prelude::*;

use crate::closing::add_close_shortcuts;

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

pub fn show_about(window: &adw::ApplicationWindow) {
    let dialog = adw::AboutDialog::builder()
        .application_name("ortograf")
        .comments(ortograf::DESCRIPTION)
        .version(ortograf::VERSION)
        .website(REPOSITORY)
        .issue_url(format!("{REPOSITORY}/issues"))
        .license_type(gtk::License::MitX11)
        .build();
    add_close_shortcuts(dialog.upcast_ref());
    dialog.present(Some(window));
}
