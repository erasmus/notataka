//! "Clean up with…": pick a provider for this note only.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Align, Box, Label, ListBox, ListBoxRow, Orientation, Popover};
use notataka_core::UsableProvider;

#[derive(Clone)]
pub struct ProviderPopover {
    popover: Popover,
    list: ListBox,
    on_pick: Rc<dyn Fn(UsableProvider)>,
    items: Rc<RefCell<Vec<UsableProvider>>>,
}

impl ProviderPopover {
    pub fn new(
        parent: &impl IsA<gtk4::Widget>,
        on_pick: impl Fn(UsableProvider) + 'static,
    ) -> Self {
        let title = Label::builder()
            .label("Clean up with\u{2026}")
            .css_classes(["notataka-group"])
            .xalign(0.0)
            .build();
        let list = ListBox::new();
        list.set_selection_mode(gtk4::SelectionMode::None);
        let col = Box::new(Orientation::Vertical, 6);
        col.set_margin_start(8);
        col.set_margin_end(8);
        col.set_margin_top(8);
        col.set_margin_bottom(8);
        col.append(&title);
        col.append(&list);
        let popover = Popover::builder().child(&col).has_arrow(false).build();
        popover.set_parent(parent);
        let this = Self {
            popover,
            list,
            on_pick: Rc::new(on_pick),
            items: Rc::new(RefCell::new(Vec::new())),
        };
        this.list.connect_row_activated({
            // Not a clone of `this`, which holds the list.
            let items = this.items.clone();
            let on_pick = this.on_pick.clone();
            let popover = this.popover.downgrade();
            move |_, row| {
                let idx = row.index();
                if idx < 0 {
                    return;
                }
                let item = items.borrow().get(idx as usize).cloned();
                if let Some(item) = item {
                    if let Some(popover) = popover.upgrade() {
                        popover.popdown();
                    }
                    on_pick(item);
                }
            }
        });
        this
    }

    pub fn open(&self, items: &[UsableProvider]) {
        while let Some(c) = self.list.first_child() {
            self.list.remove(&c);
        }
        for (i, item) in items.iter().enumerate() {
            let row = ListBoxRow::new();
            let text = if i == 0 {
                format!("{} (default)", item.label)
            } else {
                item.label.to_string()
            };
            let label = Label::builder()
                .label(text)
                .xalign(0.0)
                .halign(Align::Start)
                .margin_start(6)
                .margin_end(6)
                .margin_top(3)
                .margin_bottom(3)
                .build();
            row.set_child(Some(&label));
            self.list.append(&row);
        }
        self.items.replace(items.to_vec());
        self.popover.popup();
    }
}
