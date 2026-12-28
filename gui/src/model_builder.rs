//! The construction of the model, and the window that shows its progress.

use std::panic;

use adw::prelude::*;
use anyhow::Result;
use gtk::gio;
use ortograf::sources::fetch_model_sources;
use ortograf::user_files::replace_model;

use crate::page_window::build_page_window;

/// Downloads the data and builds the model, without blocking the windows.
pub async fn build_model(progress: &ProgressWindow) -> Result<()> {
    progress.show_step("Downloading the data…");
    let sources = run_in_thread(fetch_model_sources).await?;
    progress.show_step("Building the model…");
    run_in_thread(move || replace_model(&sources)).await
}

async fn run_in_thread<T: Send + 'static>(task: impl FnOnce() -> T + Send + 'static) -> T {
    let result = gio::spawn_blocking(task).await;
    result.unwrap_or_else(|panic| panic::resume_unwind(panic))
}

pub struct ProgressWindow {
    window: adw::ApplicationWindow,
    page: adw::StatusPage,
}

impl ProgressWindow {
    pub fn open(application: &adw::Application) -> Self {
        let spinner = gtk::Spinner::builder()
            .spinning(true)
            .width_request(32)
            .height_request(32)
            .build();
        let page = adw::StatusPage::builder()
            .description(
                "The correction needs a model, which is built once. This can take a \
                 few minutes, and goes on when this window is closed.",
            )
            .child(&spinner)
            .build();
        let window = build_page_window(application, &page);
        // The application ends with its last window, and the construction with
        // it.
        window.set_hide_on_close(true);
        window.present();
        Self { window, page }
    }

    fn show_step(&self, step: &str) {
        self.page.set_title(step);
    }

    /// Tells whether the user has kept the window open.
    pub fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    pub fn close(&self) {
        // Unlike "close", this also works on a hidden window.
        self.window.destroy();
    }
}
