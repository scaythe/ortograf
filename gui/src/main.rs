//! A window that corrects a text while it is typed, and gives it back to the
//! application used before.

mod about;
mod closing;
mod corrector;
mod editor;
mod keyboard;
mod model_builder;
mod page_window;

use adw::prelude::*;
use gtk::glib::{self, ExitCode};
use ortograf::user_files::has_model;

use closing::set_window_close_shortcuts;
use corrector::Corrector;
use editor::{COPY_SHORTCUT, Editor, INSERT_SHORTCUT};
use model_builder::{ProgressWindow, build_model};
use page_window::build_page_window;

const APPLICATION_ID: &str = "io.github.scaythe.Ortograf";

fn main() -> ExitCode {
    let application = adw::Application::builder()
        .application_id(APPLICATION_ID)
        .build();
    application.connect_startup(set_shortcuts);
    application.connect_activate(show_window);
    application.run()
}

fn set_shortcuts(application: &adw::Application) {
    application.set_accels_for_action("win.insert", &[INSERT_SHORTCUT]);
    application.set_accels_for_action("win.copy", &[COPY_SHORTCUT]);
    set_window_close_shortcuts(application);
}

/// Shows the window that is already open, or a new one.
fn show_window(application: &adw::Application) {
    match application.active_window() {
        Some(window) => window.present(),
        None => open_window(application),
    }
}

fn open_window(application: &adw::Application) {
    match has_model() {
        Ok(true) => open_editor(application),
        Ok(false) => open_progress_window(application),
        Err(error) => open_error_window(application, &error),
    }
}

/// Opens the window before the construction starts, because the application
/// ends when it has no window.
fn open_progress_window(application: &adw::Application) {
    let progress = ProgressWindow::open(application);
    glib::spawn_future_local(prepare_model(application.clone(), progress));
}

/// Builds the model, then opens the editor if the user still waits for it.
async fn prepare_model(application: adw::Application, progress: ProgressWindow) {
    match build_model(&progress).await {
        Ok(()) if progress.is_visible() => open_editor(&application),
        Ok(()) => (),
        Err(error) => open_error_window(&application, &error),
    }
    progress.close();
}

fn open_editor(application: &adw::Application) {
    match Corrector::open() {
        Ok(corrector) => Editor::open(application, corrector),
        Err(error) => open_error_window(application, &error),
    }
}

fn open_error_window(application: &adw::Application, error: &anyhow::Error) {
    let page = adw::StatusPage::builder()
        .icon_name("dialog-error-symbolic")
        .title("Texts cannot be corrected")
        .description(glib::markup_escape_text(&format!("{error:#}")))
        .build();
    build_page_window(application, &page).present();
}
