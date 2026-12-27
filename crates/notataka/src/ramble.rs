use std::cell::RefCell;
use std::rc::Rc;

use gtk4::Application;
use notataka_core::{ramble_choice, RambleChoice};

use crate::ctx::Ctx;

pub const TRANSCRIBING_MESSAGE: &str = "Still transcribing the last ramble";

/// Longest notification body; the rest is cut with an ellipsis.
pub const NOTIFICATION_MAX: usize = 300;

/// The body handed to `notify-send`: notification daemons render the body as
/// markup, and it can carry a file name or a provider's error text, so `&`,
/// `<` and `>` are escaped and the length is bounded.
pub fn notification_body(message: &str) -> String {
    let mut body: String = message.chars().take(NOTIFICATION_MAX).collect();
    if message.chars().count() > NOTIFICATION_MAX {
        body.push('\u{2026}');
    }
    body.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Say `message` in the focused window's pill, or as a desktop notification
/// when no window here can show it.
pub fn announce(message: &str) {
    if !crate::pill::say(message, false) {
        notify(message);
    }
}

/// `announce` for something that did not work.
pub fn announce_failure(message: &str) {
    if !crate::pill::say(message, true) {
        notify(message);
    }
}

/// Always a desktop notification, for what must not be gone in five seconds.
///
/// Never waits for `notify-send`: a slow or hung notification daemon would
/// freeze the window at every message. The child is reaped on a
/// thread, which also prints the message when it could not be shown.
pub fn notify(message: &str) {
    let child = std::process::Command::new("notify-send")
        .args([
            "--app-name=Notataka",
            "--icon=io.github.erasmus.notataka",
            "--",
        ])
        .arg("Notataka")
        .arg(notification_body(message))
        .stdin(std::process::Stdio::null())
        .spawn();
    let message = message.to_string();
    match child {
        Ok(mut child) => {
            std::thread::spawn(move || match child.wait() {
                Ok(code) if code.success() => {}
                _ => eprintln!("{message}"),
            });
        }
        Err(_) => eprintln!("{message}"),
    }
}

pub fn announce_transcribing() {
    announce(TRANSCRIBING_MESSAGE);
}

/// `Super+R`: stop a live ramble, refuse while a transcript is in flight, or open the window.
pub fn handle(app: &Application, ctx: Rc<RefCell<Ctx>>) {
    let open = crate::ramble_window::open_window();
    let recording = open
        .as_ref()
        .is_some_and(|w| w.is_recording() || w.is_stopping());
    let transcribing = crate::ramble_window::any_transcribing();
    match ramble_choice(recording, transcribing) {
        RambleChoice::Stop => {
            if let Some(w) = open {
                w.stop();
            }
        }
        RambleChoice::BusyTranscribing => announce_transcribing(),
        RambleChoice::Start => crate::ramble_window::present(app, ctx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_body_escapes_markup_and_is_bounded() {
        assert_eq!(
            notification_body("Could not import \"<b>x</b> & y.txt\""),
            "Could not import \"&lt;b&gt;x&lt;/b&gt; &amp; y.txt\""
        );
        let long = notification_body(&"a".repeat(5000));
        assert_eq!(long.chars().count(), NOTIFICATION_MAX + 1);
        assert!(long.ends_with('\u{2026}'));
        assert_eq!(notification_body("plain"), "plain");
    }
}
