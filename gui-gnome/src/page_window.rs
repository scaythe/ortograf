//! A window that only shows a page, such as a progress or an error.

pub fn build_page_window(
    application: &adw::Application,
    page: &adw::StatusPage,
) -> adw::ApplicationWindow {
    let content = adw::ToolbarView::builder().content(page).build();
    content.add_top_bar(&adw::HeaderBar::new());
    adw::ApplicationWindow::builder()
        .application(application)
        .title("ortograf")
        .default_width(600)
        .default_height(400)
        .content(&content)
        .build()
}
