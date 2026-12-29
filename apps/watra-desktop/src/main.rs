#![recursion_limit = "256"]

mod address_input;
mod address_layout;
mod address_suggestions;
mod bookmarks;
mod browser_session;
mod browser_shell;
mod chrome_theme;
mod content_blocking;
mod diagnostics;
mod downloads;
mod history;
mod localization;
mod media_playback;
mod motion;
mod page_darkening;
mod platform;
mod profile_database;
mod renderer_host;
mod session_store;
mod settings;
mod site_data;
mod space_appearance;
mod split_view;

#[cfg(target_os = "macos")]
pub(crate) use platform::{cef_application, cef_pump, window_chrome};

fn main() {
    platform::run();
}
