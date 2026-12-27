//! Background controls for the isolated session recovery fixture.

use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use std::io;
use std::sync::mpsc::{Receiver, sync_channel};

#[derive(Debug, PartialEq)]
pub(super) enum Command {
    NextSpace,
    Reload,
}

pub(super) fn enabled(requested: bool, debug: bool, isolated: bool) -> Result<bool, &'static str> {
    if requested && !(debug && isolated) {
        return Err("WATRA_BACKGROUND_FIXTURE requires an isolated debug profile");
    }
    Ok(requested)
}

pub(super) fn start() -> Option<Receiver<Command>> {
    // GPUI sets the regular activation policy just before its launch callback.
    let app = NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap());
    if !app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited) {
        return None;
    }
    let (sender, receiver) = sync_channel(1);
    // Never block the UI thread waiting for the parent process.
    std::thread::spawn(move || {
        for command in commands(io::stdin().lock()) {
            if sender.send(command).is_err() {
                break;
            }
        }
    });
    Some(receiver)
}

fn commands(input: impl io::BufRead) -> impl Iterator<Item = Command> {
    input.bytes().map_while(|byte| match byte.ok()? {
        b'N' => Some(Command::NextSpace),
        b'R' => Some(Command::Reload),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::{Command, commands};

    #[test]
    fn only_accept_fixture_commands_until_invalid_input() {
        let received: Vec<_> = commands(&b"NR?N"[..]).collect();
        assert_eq!(received, [Command::NextSpace, Command::Reload]);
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
