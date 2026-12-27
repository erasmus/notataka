//! The menu button on the Library header.

use gtk4::gio;
use gtk4::prelude::*;
use gtk4::{Box, Image, Label, MenuButton, Orientation};

pub fn menu_button() -> MenuButton {
    let menu = gio::Menu::new();
    menu.append(Some("Export to Obsidian\u{2026}"), Some("win.export"));
    menu.append(Some("Preferences"), Some("win.prefs"));
    menu.append(Some("Keys and options"), Some("win.help"));
    // GTK menus draw no icon beside a text item, so About is a custom row
    // carrying the Notataka mark.
    let about = gio::MenuItem::new(None, None);
    about.set_attribute_value("custom", Some(&"about".to_variant()));
    menu.append_item(&about);
    let content = Image::builder()
        .icon_name(crate::icons::MORE)
        .pixel_size(crate::icons::PIXEL_SIZE)
        .build();
    let button = MenuButton::builder()
        .child(&content)
        .menu_model(&menu)
        .tooltip_text("Menu")
        .build();
    if let Some(popover) = button
        .popover()
        .and_then(|p| p.downcast::<gtk4::PopoverMenu>().ok())
    {
        let row = Box::new(Orientation::Horizontal, 8);
        row.append(
            &Image::builder()
                .icon_name(crate::icons::LOGO)
                .pixel_size(crate::icons::PIXEL_SIZE)
                .build(),
        );
        row.append(&Label::new(Some("About Notataka")));
        let about = gtk4::Button::builder()
            .child(&row)
            .action_name("win.about")
            .has_frame(false)
            .css_classes(["flat"])
            .build();
        about.connect_clicked({
            let popover = popover.downgrade();
            move |_| {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
            }
        });
        popover.add_child(&about, "about");
    }
    button
}

pub fn show_about(parent: &impl IsA<gtk4::Window>) {
    gtk4::AboutDialog::builder()
        .transient_for(parent)
        .modal(true)
        .program_name("Notataka")
        .version(env!("CARGO_PKG_VERSION"))
        .comments("Instant notes for Omarchy")
        .logo_icon_name("io.github.erasmus.notataka")
        .website(env!("CARGO_PKG_REPOSITORY"))
        .build()
        .present();
}
