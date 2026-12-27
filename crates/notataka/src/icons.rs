//! Notataka's own icon set (Phosphor, regular weight), compiled into the binary
//! so the app looks the same under any system icon theme.
//!
//! They show at 16px, where one pixel is 16 units of the 256-unit drawing.
//! Straight strokes must start and end on multiples of 16, or they blur over
//! two pixels. Phosphor's own folder, plus, page and grid are half a pixel
//! off, so ours are shifted by 8 units.

use gtk4::gio;
use gtk4::prelude::*;

pub const SAVED: &str = "notataka-saved-symbolic";
pub const TRASH: &str = "notataka-trash-symbolic";
pub const PIN: &str = "notataka-pin-symbolic";
pub const SEARCH: &str = "notataka-search-symbolic";
pub const MORE: &str = "notataka-more-symbolic";
pub const LIBRARY: &str = "notataka-library-symbolic";
pub const FOLDER: &str = "notataka-folder-symbolic";
pub const PLUS: &str = "notataka-plus-symbolic";
pub const TRANSCRIPT: &str = "notataka-transcript-symbolic";
pub const CLEAN: &str = "notataka-clean-symbolic";
pub const CLOUD: &str = "notataka-cloud-symbolic";
pub const CLOSE: &str = "notataka-close-symbolic";
pub const UNDO: &str = "notataka-undo-symbolic";
pub const CARET_RIGHT: &str = "notataka-caret-right-symbolic";
pub const CARET_DOWN: &str = "notataka-caret-down-symbolic";
pub const LOGO: &str = "notataka-logo-symbolic";
pub const CHECK: &str = "notataka-check-symbolic";
pub const WARNING: &str = "notataka-warning-symbolic";

/// Every name above, for the test that each one has a file.
#[cfg_attr(not(test), allow(dead_code))]
pub const ALL: &[&str] = &[
    SAVED,
    TRASH,
    PIN,
    SEARCH,
    MORE,
    LIBRARY,
    FOLDER,
    PLUS,
    TRANSCRIPT,
    CLEAN,
    CLOUD,
    CLOSE,
    UNDO,
    CARET_RIGHT,
    CARET_DOWN,
    LOGO,
    CHECK,
    WARNING,
];

pub const PIXEL_SIZE: i32 = 16;

/// Call once, after GTK is initialised (application startup).
pub fn register() {
    gio::resources_register_include!("notataka-icons.gresource").expect("notataka icons resource");
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::IconTheme::for_display(&display)
            .add_resource_path("/io/github/erasmus/notataka/icons");
    }
}

/// GtkSearchEntry draws its own magnifier and clear icons from the system
/// theme; point both at ours.
pub fn style_search(entry: &gtk4::SearchEntry) {
    let mut images = Vec::new();
    let mut child = entry.first_child();
    while let Some(widget) = child {
        if let Ok(image) = widget.clone().downcast::<gtk4::Image>() {
            images.push(image);
        }
        child = widget.next_sibling();
    }
    if let Some(first) = images.first() {
        first.set_icon_name(Some(SEARCH));
    }
    if images.len() > 1 {
        if let Some(last) = images.last() {
            last.set_icon_name(Some(CLOSE));
        }
    }
}

/// Change the icon a search entry starts with, after `style_search`.
pub fn set_entry_icon(entry: &gtk4::SearchEntry, name: &str) {
    if let Some(image) = entry.first_child().and_downcast::<gtk4::Image>() {
        image.set_icon_name(Some(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_a_file_and_a_resource_entry() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/icons");
        let manifest = std::fs::read_to_string(format!("{dir}/icons.gresource.xml")).unwrap();
        for name in ALL {
            let rel = format!("scalable/actions/{name}.svg");
            assert!(
                std::path::Path::new(&format!("{dir}/{rel}")).is_file(),
                "{rel} missing"
            );
            assert!(manifest.contains(&rel), "{rel} not in icons.gresource.xml");
        }
    }

    #[test]
    fn no_system_icon_names_are_left() {
        let src = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        for entry in std::fs::read_dir(src).unwrap().flatten() {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            for (i, line) in text.lines().enumerate() {
                let Some(start) = line.find("-symbolic\"") else {
                    continue;
                };
                let quoted = &line[..start];
                let name = quoted.rsplit('"').next().unwrap_or("");
                assert!(
                    name.starts_with("notataka-") || name.ends_with("io.github.erasmus.notataka"),
                    "{}:{}: system icon name {name}",
                    entry.path().display(),
                    i + 1
                );
            }
        }
    }
}
