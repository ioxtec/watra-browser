//! Background controls for the isolated session recovery fixture.

use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use std::io;
use std::sync::mpsc::{Receiver, sync_channel};

#[derive(Debug, PartialEq)]
pub(super) enum Command {
    ScanSites,
    ClearCache,
    ClearSite,
    ClearSpaceAndQuit,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    PrivateSpace,
    Quit,
    NextSpace,
    Reload,
}

impl Command {
    pub(super) fn apply(
        self,
        shell: &mut crate::browser_shell::BrowserShell,
        window: &mut gpui::Window,
        quitting: &std::cell::Cell<bool>,
    ) {
        use crate::site_data::{Request, origin};
        let space = shell.active_space_id().to_owned();
        match self {
            Self::ZoomIn => shell.zoom_page(crate::renderer_host::PageZoom::In),
            Self::ZoomOut => shell.zoom_page(crate::renderer_host::PageZoom::Out),
            Self::ResetZoom => shell.zoom_page(crate::renderer_host::PageZoom::Reset),
            Self::Quit => quitting.set(true),
            Self::PrivateSpace => {
                let Some(mut url) = shell
                    .current_page_url()
                    .and_then(|s| url::Url::parse(&s).ok())
                else {
                    return;
                };
                if url.host_str() != Some("127.0.0.1") {
                    return;
                }
                url.set_fragment(Some("private-fixture-only"));
                let count = shell.spaces().len();
                shell.create_private_space(window);
                let spaces = shell.spaces();
                if spaces.len() > count
                    && let Some((id, ..)) = spaces.last()
                {
                    let id = id.to_string();
                    shell.navigate_in_space(
                        &id,
                        url.as_str(),
                        crate::browser_shell::SpaceNavigationTarget::CurrentTab,
                        window,
                    );
                }
            }
            Self::NextSpace => shell.switch_space_relative(1, window),
            Self::Reload => shell.reload_page(),
            Self::ScanSites => shell.scan_sites(&space),
            Self::ClearCache => shell.start_site_task(&space, Request::Cache),
            Self::ClearSite => {
                if let Some(site) = shell.current_page_url().as_deref().and_then(origin) {
                    shell.start_site_task(&space, Request::Clear(site));
                }
            }
            Self::ClearSpaceAndQuit => {
                shell.schedule_space_clear(&space, true);
                quitting.set(true);
            }
        }
    }
}

pub(super) fn enabled(requested: bool, debug: bool, isolated: bool) -> Result<bool, &'static str> {
    if requested && !(debug && isolated) {
        return Err("WATRA_BACKGROUND_FIXTURE requires an isolated debug profile");
    }
    Ok(requested)
}

pub(super) fn allows_policy(policy: NSApplicationActivationPolicy) -> bool {
    policy == NSApplicationActivationPolicy::Prohibited
}

pub(super) fn activation_disabled() -> bool {
    let app = NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap());
    allows_policy(app.activationPolicy()) && !app.isActive()
}

// Keep this status in sync with the recovery runner, including during teardown.
const FOREGROUND_EXIT: i32 = 86;

pub(super) fn require_hidden() {
    let app = NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap());
    if !allows_policy(app.activationPolicy())
        || app.isActive()
        || app
            .windows()
            .iter()
            .any(|window| window.isVisible() || window.isKeyWindow())
    {
        eprintln!(
            "Background fixture lost isolation from the desktop: active={}, policy={:?}",
            app.isActive(),
            app.activationPolicy()
        );
        for window in app.windows().iter() {
            if window.isVisible() || window.isKeyWindow() {
                eprintln!(
                    "Window {:?}: visible={}, key={}, level={}",
                    objc2::runtime::AnyObject::class(&window).name(),
                    window.isVisible(),
                    window.isKeyWindow(),
                    window.level()
                );
            }
        }
        std::process::exit(FOREGROUND_EXIT);
    }
}

pub(super) fn start() -> Receiver<Command> {
    require_hidden();
    let (sender, receiver) = sync_channel(1);
    // Never block the UI thread waiting for the parent process.
    std::thread::spawn(move || {
        for command in commands(io::stdin().lock()) {
            if sender.send(command).is_err() {
                break;
            }
        }
    });
    receiver
}

fn commands(input: impl io::BufRead) -> impl Iterator<Item = Command> {
    input.bytes().map_while(|byte| match byte.ok()? {
        b'S' => Some(Command::ScanSites),
        b'H' => Some(Command::ClearCache),
        b'C' => Some(Command::ClearSite),
        b'Q' => Some(Command::ClearSpaceAndQuit),
        b'+' => Some(Command::ZoomIn),
        b'-' => Some(Command::ZoomOut),
        b'0' => Some(Command::ResetZoom),
        b'P' => Some(Command::PrivateSpace),
        b'X' => Some(Command::Quit),
        b'N' => Some(Command::NextSpace),
        b'R' => Some(Command::Reload),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::{Command, commands};

    #[test]
    fn fixture_rejects_gpui_activation_and_unknown_policies() {
        use objc2_app_kit::NSApplicationActivationPolicy as Policy;
        assert!(super::allows_policy(Policy::Prohibited));
        for policy in [Policy::Regular, Policy::Accessory, Policy(-1)] {
            assert!(!super::allows_policy(policy));
        }
    }

    #[test]
    fn only_accept_fixture_commands_until_invalid_input() {
        let received: Vec<_> = commands(&b"PXNRSHCQ?N"[..]).collect();
        assert_eq!(
            received,
            [
                Command::PrivateSpace,
                Command::Quit,
                Command::NextSpace,
                Command::Reload,
                Command::ScanSites,
                Command::ClearCache,
                Command::ClearSite,
                Command::ClearSpaceAndQuit
            ]
        );
    }

    #[test]
    fn background_mode_requires_explicit_isolated_debug_launch() {
        for debug in [false, true] {
            for isolated in [false, true] {
                assert_eq!(super::enabled(false, debug, isolated), Ok(false));
                let requested = super::enabled(true, debug, isolated);
                if debug && isolated {
                    assert_eq!(requested, Ok(true));
                } else {
                    assert!(requested.is_err());
                }
            }
        }
    }
}
