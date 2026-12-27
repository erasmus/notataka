use gtk4::glib::prelude::IsA;
use gtk4::prelude::*;
use gtk4::CssProvider;
use notataka_core::ThemeColors;

use crate::md_style;

pub fn apply(widget: &impl IsA<gtk4::Widget>, colors: &ThemeColors) {
    let css = format!(
        r##"
* {{
  border-radius: 0;
}}
textview.notataka-blank {{
  font-size: {blank_scale}em;
}}
window.notataka, window.notataka-capture, window.notataka-panel, window.notataka-prefs {{
  background-color: {bg};
  color: {fg};
}}
window.notataka-ramble {{
  background-color: {bg};
}}
.notataka-list {{
  background-color: {side};
  color: {fg};
}}
.notataka-list list, .notataka-list row {{
  background-color: transparent;
  color: {fg};
}}
.notataka-list row:hover {{
  background-color: alpha({fg}, 0.05);
}}
.notataka-list row:selected {{
  background-color: alpha({accent}, 0.14);
  box-shadow: inset 2px 0 {accent};
  color: {fg};
}}
.notataka-search, .notataka-search > text {{
  background-color: {bg};
  color: {fg};
  border-color: {muted};
}}
.notataka-search image {{
  color: {dim};
}}
.notataka-group {{
  color: {dim};
  font-size: 0.8em;
  font-weight: 600;
  letter-spacing: 0.06em;
}}
.notataka-raw {{
  color: {dim};
  font-size: 0.85em;
}}
.notataka-pin {{
  color: {dim};
}}
.notataka-snippet {{
  color: alpha({fg}, 0.72);
  font-size: 0.95em;
}}
.notataka-date {{
  font-size: 0.95em;
}}
textview, textview > text {{
  background-color: {bg};
  color: {fg};
  caret-color: {accent};
}}
.notataka-hint, .notataka-meta, .notataka-empty {{
  color: {dim};
}}
.notataka-icon {{
  padding: 4px;
  min-width: 28px;
  min-height: 28px;
}}
.notataka-icon:hover {{
  background-color: {list};
}}
.notataka-save-idle {{
  opacity: 0.28;
}}
.notataka-save-saved {{
  color: {dim};
  opacity: 1;
}}
.notataka-save-error {{
  color: {accent};
  opacity: 1;
}}
.notataka-cleaning {{
  margin: 6px;
}}
.notataka-dimmed:not(:hover) {{
  opacity: 0.4;
}}
.notataka-pinned {{
  color: {accent};
}}
.notataka-loader {{
  color: {accent};
}}
.notataka-save {{
  padding: 6px;
}}
.notataka-trash {{
  color: {danger};
  border: 1px solid alpha({danger}, 0.4);
}}
.notataka-trash:hover {{
  background-color: alpha({danger}, 0.12);
}}
.notataka-delete-forever {{
  color: {danger};
}}
.notataka-kbd {{
  font-size: 0.75em;
  padding: 1px 6px;
  background-color: {list};
  color: {fg};
}}
.notataka-ramble {{
  color: {accent};
}}
.notataka-ramble-brand {{
  color: {dim};
  font-weight: 600;
}}
.notataka-ramble-state {{
  font-weight: 600;
  color: {dim};
}}
.notataka-ramble-live {{
  color: {accent};
}}
.notataka-ramble-armed {{
  color: {fg};
}}
.notataka-ramble-copy {{
  color: {fg};
  font-size: 1.05em;
}}
.notataka-ramble-elapsed {{
  font-size: 1.4em;
  font-family: monospace;
}}
.notataka-ramble-stop {{
  padding: 6px 18px;
}}
.notataka-fold {{
  color: {dim};
  background: none;
  box-shadow: none;
  font-size: 1.3em;
  padding: 0;
  min-width: 0;
  min-height: 0;
}}
.notataka-fold:hover {{
  color: {fg};
}}
.notataka-hints {{
  padding: 5px 16px;
  border-top: 1px solid alpha({muted}, 0.5);
  font-size: 0.88em;
}}
.notataka-hint-key {{
  color: alpha({fg}, 0.8);
  font-weight: 600;
}}
.notataka-pill {{
  background-color: {list};
  color: {fg};
  padding: 6px 13px;
  box-shadow: 0 2px 8px alpha(black, 0.3);
}}
/* The countdown round the edge: hardly more than the pill's own fill. */
.notataka-pill-line {{
  color: mix({list}, {muted}, 0.5);
}}
.notataka-pill, .notataka-pill-line {{
  transition: opacity 450ms ease-in;
}}
.notataka-pill-setting .notataka-pill, .notataka-pill-setting .notataka-pill-line {{
  opacity: 0.35;
}}
.notataka-pill-icon {{
  color: {accent};
}}
.notataka-pill-icon.notataka-pill-error {{
  color: {danger};
}}
.notataka-pill-undo {{
  color: {accent};
  background: none;
  border: none;
  box-shadow: none;
  padding: 0;
  min-width: 0;
  min-height: 0;
}}
.notataka-pill-undo:hover {{
  text-decoration: underline;
}}
.notataka-pill-key {{
  color: {dim};
  font-size: 0.85em;
}}
.notataka-cloud {{
  color: {dim};
}}
.notataka-confirm {{
  color: {fg};
}}
.notataka-confirm-send {{
  color: {accent};
}}
.notataka-armed {{
  color: {accent};
  font-size: 0.85em;
}}
.notataka-list separator {{
  background-color: alpha({muted}, 0.5);
  min-height: 1px;
}}
.notataka-library-header {{
  padding: 9px 16px;
  border-bottom: 1px solid alpha({muted}, 0.5);
}}
.notataka-brand {{
  font-weight: 700;
  letter-spacing: 0.06em;
}}
.notataka-home {{
  color: {fg};
  background: none;
  box-shadow: none;
  padding: 0;
  min-height: 0;
}}
gridview.notataka-grid {{
  background-color: transparent;
}}
gridview.notataka-grid > child {{
  padding: 4px;
  background-color: transparent;
}}
/* Adwaita gives every box in a grid cell a 12px margin and 8px of extra
   spacing; tiles fill their cell instead. */
gridview.notataka-grid > child box {{
  margin: 0;
  border-spacing: 0;
}}
gridview.notataka-grid > child:selected {{
  background-color: transparent;
}}
.notataka-tile {{
  border: 1px solid transparent;
  background-color: alpha({fg}, 0.05);
  padding: 8px 12px;
}}
gridview.notataka-grid > child:hover .notataka-tile {{
  background-color: alpha({fg}, 0.08);
}}
gridview.notataka-grid > child:selected .notataka-tile {{
  border-color: {accent};
  background-color: alpha({accent}, 0.14);
}}
gridview.notataka-grid > child:focus-visible {{
  outline: none;
}}
gridview.notataka-grid > child:focus-visible .notataka-tile {{
  outline: 1px solid {accent};
  outline-offset: 1px;
}}
/* On a selected tile the ring thickens its border, not a second line. */
gridview.notataka-grid > child:selected:focus-visible .notataka-tile {{
  outline-width: 2px;
  outline-offset: -2px;
}}
.notataka-tile-title {{
  font-weight: 700;
}}
.notataka-tile .notataka-date {{
  font-size: 0.88em;
}}
.notataka-folders {{
  padding: 12px 16px 2px;
}}
.notataka-chip-button {{
  background: none;
  box-shadow: none;
  border: none;
  outline: none;
  padding: 0;
  min-width: 0;
  min-height: 0;
  font-weight: inherit;
}}
.notataka-chip {{
  background-color: {list};
  color: {fg};
  padding: 5px 12px;
}}
.notataka-chip-button:hover .notataka-chip {{
  background-color: {sel};
}}
/* Transcripts and the trash: a folder's chip, but quiet. */
.notataka-place .notataka-chip {{
  background: none;
  color: {dim};
}}
.notataka-place:hover .notataka-chip {{
  background: none;
  color: {fg};
}}
/* One ring, inside the chip: the scroller around the chips clips anything
   outside them. */
.notataka-chip-button:focus .notataka-chip {{
  outline: 1px solid {accent};
  outline-offset: -1px;
}}
/* The filter that is on looks like a selected note; the keyboard's ring
   thickens its edge. */
.notataka-folders .notataka-chip-on .notataka-chip {{
  color: {fg};
  background-color: alpha({accent}, 0.14);
  outline: 1px solid {accent};
  outline-offset: -1px;
}}
.notataka-folders .notataka-chip-on:focus-visible .notataka-chip {{
  outline-width: 2px;
  outline-offset: -2px;
}}
.notataka-chip-new {{
  background: none;
  color: {dim};
  outline: 1px solid alpha({muted}, 0.7);
  outline-offset: -1px;
}}
.notataka-chip-entry, .notataka-chip-entry > text {{
  background: none;
  box-shadow: none;
  outline: none;
  border: none;
  min-height: 0;
  padding: 0;
}}
/* Where a dragged note would land. */
.notataka-folders .notataka-chip:drop(active), .notataka-home:drop(active) {{
  background-color: alpha({accent}, 0.25);
  color: {fg};
  box-shadow: none;
  outline: 2px solid {accent};
  outline-offset: -2px;
}}
.notataka-drag {{
  background-color: {bg};
  color: {fg};
  border: 1px solid {accent};
  padding: 5px 12px;
}}
.notataka-note-folder {{
  color: {dim};
  font-size: 0.88em;
}}
.notataka-note-folder:not(:hover) {{
  background: none;
  box-shadow: none;
}}
.notataka-note-folder:hover {{
  color: {fg};
}}
.notataka-fold-row {{
  background: none;
  box-shadow: none;
}}
.notataka-fold-row:hover {{
  background-color: alpha({fg}, 0.05);
}}
.notataka-info {{
  color: {dim};
  font-size: 0.88em;
  padding: 10px 16px 0;
}}
.notataka-fold-row {{
  color: {dim};
  padding: 5px 12px;
  border-top: 1px solid alpha({muted}, 0.5);
}}
/* The line looks like a selected note while the keyboard is on it. */
button.notataka-fold-row:focus {{
  background-color: alpha({accent}, 0.14);
  outline: 1px solid {accent};
  outline-offset: -1px;
}}
.notataka-fold-title {{
  color: {fg};
  font-weight: 600;
}}
.notataka-selbar {{
  padding: 4px 16px;
  border-top: 1px solid {accent};
  background-color: alpha({accent}, 0.10);
  font-size: 0.92em;
}}
.notataka-selbar-count {{
  font-weight: 700;
}}
.notataka-selbar-button {{
  padding: 1px 10px;
  min-height: 0;
}}
.notataka-selbar-move {{
  color: {accent};
}}
.notataka-selbar-trash {{
  color: {danger};
}}
.notataka-preview-scrim {{
  background-color: alpha({bg}, 0.3);
}}
.notataka-preview {{
  background-color: {bg};
  border: 1px solid {accent};
}}
.notataka-preview-head {{
  padding: 12px 18px 8px;
  border-bottom: 1px solid alpha({muted}, 0.5);
}}
.notataka-preview-title {{
  font-weight: 700;
  font-size: 1.25em;
}}
selection {{
  background-color: {sel};
  color: {fg};
}}
"##,
        bg = colors.background,
        side = colors.sidebar,
        list = colors.lighter_background,
        fg = colors.foreground,
        dim = colors.dark_foreground,
        accent = colors.accent,
        sel = colors.selection,
        muted = colors.muted,
        danger = colors.danger,
        blank_scale = notataka_core::heading_scale(1),
    );
    // Square corners everywhere (Omarchy): the `*` rule above wins over the
    // GTK theme because this provider sits at application priority.
    // Stock widgets (buttons, chips, scrollbars) follow GTK's own light/dark
    // variant, so match it to the page rather than the desktop preference.
    if let Some(settings) = gtk4::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(colors.is_dark());
    }
    // One display-wide provider, reloaded in place. Adding a new provider per
    // window or per theme change accumulated them for the life of the process.
    PROVIDER.with(|cell| {
        let display = widget.display();
        let provider = cell.get_or_init(|| {
            let provider = CssProvider::new();
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            provider
        });
        provider.load_from_string(&css);
    });
}

thread_local! {
    static PROVIDER: std::cell::OnceCell<CssProvider> = const { std::cell::OnceCell::new() };
}

pub fn reload_all(app: &gtk4::Application) {
    let colors = ThemeColors::load();
    for win in app.windows() {
        apply(&win, &colors);
        restyle_editors(&win, &colors);
    }
}

fn restyle_editors(widget: &impl IsA<gtk4::Widget>, colors: &ThemeColors) {
    let widget = widget.as_ref();
    if let Some(view) = widget.downcast_ref::<gtk4::TextView>() {
        if view.has_css_class("notataka-editor") {
            md_style::recolor_and_apply(view, colors);
        }
    }
    let mut child = widget.first_child();
    while let Some(c) = child {
        restyle_editors(&c, colors);
        child = c.next_sibling();
    }
}
