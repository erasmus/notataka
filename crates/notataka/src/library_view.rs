//! The Library page: a grid of notes, newest first, under a row of folders.
//! The more recently a note was edited, the more of its text its tile shows;
//! in a crowded Library, notes older than 30 days fold away under a line of
//! their own.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use gtk4::gdk::{DragAction, Key, ModifierType};
use gtk4::gio;
use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Align, Box, Button, DragSource, DropTarget, Entry, GestureClick, GridView, Image, Label,
    MultiSelection, Orientation, Overlay, PolicyType, PopoverMenu, ScrolledWindow, SearchEntry,
    SignalListItemFactory,
};
use notataka_core::{
    library_items, live_location, new_note_folder, splice_between, GridLayout, Landing,
    LibraryItem, Location, Note, Pins, Splice, Step, Tier,
};

use crate::chip_layout::{self, ChipLayout};
use crate::ctx::Ctx;
use crate::fold_line::{FoldLine, CELL_PADDING};
use crate::icons;
use crate::move_popover::MovePopover;
use crate::pill::Pill;
use crate::preview::Preview;

pub const TILE_WIDTH: i32 = 240;
/// Height of three lines of folder chips; more than that scroll.
const CHIP_ROWS_MAX_HEIGHT: i32 = 100;
/// Space left and right of the grid, so tiles line up with the header.
const GRID_SIDE_MARGIN: i32 = 12;
/// A tile plus the padding of its cell.
const CELL_WIDTH: i32 = TILE_WIDTH + CELL_PADDING;
const MAX_COLUMNS: u32 = 12;

fn tile_height(tier: Tier) -> i32 {
    match tier {
        Tier::Four => 128,
        Tier::Two => 92,
        Tier::One => 74,
        Tier::TitleOnly => 36,
    }
}

/// What the Library asks the window to show in the Note view.
pub enum Open {
    Note(PathBuf),
    /// A new note in this folder (`None` is the vault root).
    New(Option<String>),
    Trashed(PathBuf),
    Transcript(PathBuf),
}

/// Told `(from, to)` for each note a move changed.
pub type MovedHook = std::boxed::Box<dyn Fn(&[(PathBuf, PathBuf)])>;

/// Told which notes went to the trash.
pub type TrashedHook = std::boxed::Box<dyn Fn(&[PathBuf])>;

pub struct Hooks {
    pub open: std::boxed::Box<dyn Fn(Open)>,
    /// Notes were moved to the trash from the Library.
    pub trashed: TrashedHook,
    /// Notes were moved to another folder: `(from, to)`.
    pub moved: MovedHook,
}

/// One note in the grid. `older` notes (last edited more than 30 days ago)
/// are the tail the fold shows when it is open.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Tile {
    note: Note,
    older: bool,
}

/// What a cell of the grid holds; `GridLayout` says which goes where.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Slot {
    Note(Tile),
    /// The "Older notes" line.
    Fold,
    /// An empty cell that ends the row before or of the line.
    Gap,
}

impl Slot {
    fn tile(&self) -> Option<&Tile> {
        match self {
            Slot::Note(tile) => Some(tile),
            Slot::Fold | Slot::Gap => None,
        }
    }

    fn is_note_at(&self, path: &Path) -> bool {
        self.tile().is_some_and(|t| t.note.path == path)
    }
}

/// The parts of a bound tile that change with its tier.
struct Bound {
    item: gtk4::ListItem,
    body: Label,
    meta: Box,
    date_inline: Label,
}

/// The folder row as last drawn: folders with counts, then the two places.
type Shelf = (Vec<(String, usize)>, Option<usize>, Option<usize>);

#[derive(Clone)]
pub struct LibraryView(Rc<Inner>);

pub struct Inner {
    pub root: Box,
    pub inbox_hint: Label,
    pill: Pill,
    mover: RefCell<Option<MovePopover>>,
    ctx: Rc<RefCell<Ctx>>,
    hooks: Hooks,
    store: gio::ListStore,
    selection: MultiSelection,
    grid: GridView,
    search: SearchEntry,
    folders_row: Box,
    /// Holds the chips. They get a new row each time they are drawn.
    chips_scroll: ScrolledWindow,
    chips: RefCell<Box>,
    transcripts_chip: Button,
    trash_chip: Button,
    shelf: RefCell<Shelf>,
    /// While the New folder chip is a name field: the notes that go into the
    /// folder once it has a name (none for an empty folder).
    naming: RefCell<Option<Vec<PathBuf>>>,
    /// The right-click menu of a note.
    context: PopoverMenu,
    info: Label,
    overlay: Overlay,
    scroll: ScrolledWindow,
    empty: Label,
    /// The line in the grid that opens and closes the older notes, while it
    /// is in a cell.
    fold_line: RefCell<Option<FoldLine>>,
    hints: Box,
    place_hints: Box,
    selbar: Box,
    sel_count: Label,
    sel_move: Button,
    sel_new: Button,
    sel_trash: Button,
    preview: Preview,
    /// The previewed note, by path: its place in the grid can change under it.
    previewing: RefCell<Option<PathBuf>>,
    location: RefCell<Location>,
    /// What the store shows: its location, the pins its tiles were drawn
    /// with, and its cells. A refresh that finds the same leaves the grid be.
    shown: RefCell<(Location, Pins, Vec<Slot>)>,
    layout: Cell<GridLayout>,
    /// Older notes there are, shown or not.
    older: Cell<usize>,
    /// Older notes the closed fold is hiding.
    folded: RefCell<HashSet<PathBuf>>,
    fold_open: Cell<bool>,
    /// The column the arrow keys came to the line from, to leave it in.
    fold_column: Cell<usize>,
    /// Each bound tile, to find the focused tile's position and to change
    /// what it shows when its row changes.
    tiles: RefCell<HashMap<gtk4::Widget, Bound>>,
    columns: Cell<usize>,
    /// The selection was made on purpose (a click, `Ctrl+Space`), not by
    /// arrow keys landing on a tile.
    deliberate: Cell<bool>,
    hovered: RefCell<Option<gtk4::Widget>>,
    /// The pointer moved more recently than an arrow key was pressed.
    pointer_last: Cell<bool>,
    /// Where the pointer last was over a tile, in the overlay's coordinates.
    pointer_at: Cell<Option<(i32, i32)>>,
}

/// A `LibraryView` that does not keep the window's widgets alive.
pub struct WeakLibraryView(std::rc::Weak<Inner>);

impl WeakLibraryView {
    pub fn upgrade(&self) -> Option<LibraryView> {
        self.0.upgrade().map(LibraryView)
    }
}

impl Inner {
    /// Move, trash and pin apply to the vault's notes, not to the trash or
    /// the transcripts.
    fn acts_on_notes(&self) -> bool {
        matches!(*self.location.borrow(), Location::Top | Location::Folder(_))
    }
}

impl std::ops::Deref for LibraryView {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

fn tile_at(model: &impl IsA<gio::ListModel>, pos: u32) -> Option<Tile> {
    let obj = model.item(pos)?.downcast::<glib::BoxedAnyObject>().ok()?;
    let tile = obj.borrow::<Slot>().tile().cloned();
    tile
}

/// Whether the pointer can hit a grid cell itself. The empty cells beside the
/// line lie over it, so they let clicks through.
fn set_cell_target(child: &impl IsA<gtk4::Widget>, target: bool) {
    if let Some(cell) = child.as_ref().parent() {
        cell.set_can_target(target);
    }
}

/// The notes a drag carries.
type Dragged = Vec<PathBuf>;

/// Calls `on_drop` with the notes dropped on `widget`.
fn accept_notes(widget: &impl IsA<gtk4::Widget>, on_drop: impl Fn(Dragged) + 'static) {
    let target = DropTarget::new(glib::BoxedAnyObject::static_type(), DragAction::MOVE);
    let on_drop = Rc::new(on_drop);
    target.connect_drop(move |_, value, _, _| {
        let Ok(boxed) = value.get::<glib::BoxedAnyObject>() else {
            return false;
        };
        let Ok(paths) = boxed.try_borrow::<Dragged>().map(|p| p.clone()) else {
            return false;
        };
        // Later: acting on a drop redraws the chip it landed on.
        let on_drop = on_drop.clone();
        glib::idle_add_local_once(move || on_drop(paths));
        true
    });
    widget.add_controller(target);
}

/// Marks the chip of the folder or place the notes are filtered to.
const CHIP_ON: &str = "notataka-chip-on";

fn chip_box(icon: &str) -> Box {
    let chip = Box::new(Orientation::Horizontal, 8);
    chip.add_css_class("notataka-chip");
    chip.set_halign(Align::Start);
    chip.append(
        &Image::builder()
            .icon_name(icon)
            .pixel_size(icons::PIXEL_SIZE)
            .build(),
    );
    chip
}

fn chip_count(count: usize) -> Label {
    Label::builder()
        .label(count.to_string())
        .css_classes(["notataka-meta"])
        .build()
}

/// The part of a chip that takes clicks and the keyboard.
fn chip_button() -> Button {
    Button::builder()
        .has_frame(false)
        .css_classes(["notataka-chip-button"])
        .valign(Align::Start)
        .build()
}

/// Transcripts or the trash: a folder's chip without its background.
fn place_chip() -> Button {
    let button = chip_button();
    button.add_css_class("notataka-place");
    button.set_visible(false);
    button
}

/// The row the folder chips are in.
fn chip_row() -> Box {
    let row = Box::new(Orientation::Horizontal, 0);
    row.set_layout_manager(Some(ChipLayout::default()));
    row.set_hexpand(true);
    row.set_valign(Align::Start);
    row
}

fn bar_button(label: &str, chord: &str, class: &str) -> Button {
    let row = Box::new(Orientation::Horizontal, 8);
    row.append(&Label::new(Some(label)));
    row.append(
        &Label::builder()
            .label(crate::hint_bar::display(chord))
            .css_classes(["notataka-hint"])
            // Gives way first when the window is narrow.
            .ellipsize(pango::EllipsizeMode::End)
            .build(),
    );
    Button::builder()
        .child(&row)
        .css_classes(["notataka-selbar-button", class])
        .build()
}

impl LibraryView {
    pub fn new(ctx: Rc<RefCell<Ctx>>, hooks: Hooks) -> Self {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = MultiSelection::new(Some(store.clone()));
        let factory = SignalListItemFactory::new();
        let grid = GridView::new(Some(selection.clone()), Some(factory.clone()));
        grid.add_css_class("notataka-grid");
        // GTK lays a grid out edge to edge whatever its CSS padding says.
        grid.set_margin_start(GRID_SIDE_MARGIN);
        grid.set_margin_end(GRID_SIDE_MARGIN);
        grid.set_margin_top(6);
        grid.set_margin_bottom(10);
        grid.set_enable_rubberband(true);
        grid.set_min_columns(1);
        grid.set_max_columns(MAX_COLUMNS);
        grid.set_single_click_activate(false);

        // Header: brand, search, Inbox hint, menu.
        let mark = Image::builder()
            .icon_name(icons::LOGO)
            .pixel_size(12)
            .valign(Align::Center)
            .build();
        let brand = Label::builder()
            .label("NOTATAKA")
            .css_classes(["notataka-brand"])
            .build();
        // The one icon not at `icons::PIXEL_SIZE`: the mark is exactly as tall
        // as the wordmark's capitals. Its glyph fills 14 of the
        // icon's 16 rows, so the icon is 16/14 of the cap height.
        brand.connect_map({
            let mark = mark.clone();
            move |brand| {
                let (ink, _) = brand.create_pango_layout(Some("N")).pixel_extents();
                if ink.height() > 0 {
                    mark.set_pixel_size((ink.height() * 16 + 7) / 14);
                }
            }
        });
        // The brand leads back to every note, and takes notes out of a folder.
        let home_row = Box::new(Orientation::Horizontal, 7);
        home_row.append(&mark);
        home_row.append(&brand);
        let home = Button::builder()
            .child(&home_row)
            .has_frame(false)
            .focusable(false)
            .css_classes(["notataka-home"])
            .valign(Align::Center)
            .build();

        // At most 340px, never a minimum: the window must still
        // shrink to about 500px.
        let search = SearchEntry::builder()
            .placeholder_text("Search all notes")
            .css_classes(["notataka-search"])
            .width_chars(8)
            .max_width_chars(38)
            .halign(Align::Center)
            .hexpand(true)
            .build();
        icons::style_search(&search);
        let inbox_hint = Label::builder()
            .css_classes(["notataka-empty"])
            .ellipsize(pango::EllipsizeMode::End)
            .visible(false)
            .build();
        let header_end = Box::new(Orientation::Horizontal, 8);
        header_end.append(&inbox_hint);
        header_end.append(&crate::menu::menu_button());

        let header = Box::new(Orientation::Horizontal, 14);
        header.add_css_class("notataka-library-header");
        header.append(&home);
        header.append(&search);
        header.append(&header_end);

        // Folders as chips; Transcripts and the trash as chips at the right.
        let transcripts_chip = place_chip();
        let trash_chip = place_chip();
        let folders_row = Box::new(Orientation::Horizontal, chip_layout::GAP);
        folders_row.add_css_class("notataka-folders");
        // Many folders scroll in three lines of chips, so notes keep the window.
        let chips_scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(CHIP_ROWS_MAX_HEIGHT)
            .hexpand(true)
            .build();
        folders_row.append(&chips_scroll);
        folders_row.append(&transcripts_chip);
        folders_row.append(&trash_chip);

        let info = Label::builder()
            .css_classes(["notataka-info"])
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .visible(false)
            .build();

        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .vexpand(true)
            .child(&grid)
            .build();
        let empty = Label::builder()
            .css_classes(["notataka-empty"])
            .margin_top(48)
            .valign(Align::Start)
            .justify(gtk4::Justification::Center)
            .vexpand(true)
            .visible(false)
            .build();

        let content = Box::new(Orientation::Vertical, 0);
        content.append(&folders_row);
        content.append(&info);
        content.append(&scroll);
        content.append(&empty);
        let preview = Preview::new();
        let overlay = Overlay::builder().child(&content).vexpand(true).build();
        overlay.add_overlay(&preview.root);
        let pill = Pill::new();
        overlay.add_overlay(pill.widget());

        // Bottom edge: the key strip, or the selection bar in its place.
        let hints = crate::hint_bar::hint_bar(crate::hint_bar::LIBRARY_HINTS);
        let place_hints = crate::hint_bar::hint_bar(crate::hint_bar::LIBRARY_PLACE_HINTS);
        place_hints.set_visible(false);
        let sel_count = Label::builder()
            .css_classes(["notataka-selbar-count"])
            .build();
        let sel_move = bar_button("Move", "Ctrl+Shift+M", "notataka-selbar-move");
        let sel_new = Button::builder()
            .css_classes(["notataka-selbar-button", "notataka-selbar-move"])
            .build();
        let sel_trash = bar_button("Trash", "Ctrl+Shift+BackSpace", "notataka-selbar-trash");
        let selbar = Box::new(Orientation::Horizontal, 10);
        selbar.add_css_class("notataka-selbar");
        selbar.append(&sel_count);
        selbar.append(&sel_move);
        selbar.append(&sel_new);
        selbar.append(&sel_trash);
        selbar.append(
            &Label::builder()
                .label("Esc clears")
                .css_classes(["notataka-hint"])
                .ellipsize(pango::EllipsizeMode::End)
                .hexpand(true)
                .halign(Align::End)
                .build(),
        );
        selbar.set_visible(false);

        let root = Box::new(Orientation::Vertical, 0);
        root.add_css_class("notataka-library");
        root.append(&header);
        root.append(&overlay);
        root.append(&hints);
        root.append(&place_hints);
        root.append(&selbar);
        let context = PopoverMenu::from_model(None::<&gio::MenuModel>);
        context.set_has_arrow(false);
        context.set_halign(Align::Start);
        context.set_parent(&root);

        let view = LibraryView(Rc::new(Inner {
            root,
            inbox_hint,
            pill,
            mover: RefCell::new(None),
            ctx,
            hooks,
            store,
            selection,
            grid,
            search,
            folders_row,
            chips_scroll,
            chips: RefCell::new(chip_row()),
            transcripts_chip,
            trash_chip,
            shelf: RefCell::new((Vec::new(), None, None)),
            naming: RefCell::new(None),
            context,
            info,
            overlay,
            scroll,
            empty,
            fold_line: RefCell::new(None),
            hints,
            place_hints,
            selbar,
            sel_count,
            sel_move,
            sel_new,
            sel_trash,
            preview,
            previewing: RefCell::new(None),
            location: RefCell::new(Location::Top),
            shown: RefCell::new((Location::Top, Pins::default(), Vec::new())),
            folded: RefCell::new(HashSet::new()),
            fold_open: Cell::new(false),
            fold_column: Cell::new(0),
            layout: Cell::new(GridLayout::new(0, 0, false, 1)),
            older: Cell::new(0),
            tiles: RefCell::new(HashMap::new()),
            columns: Cell::new(1),
            deliberate: Cell::new(false),
            hovered: RefCell::new(None),
            pointer_last: Cell::new(false),
            pointer_at: Cell::new(None),
        }));

        view.bind_tiles(&factory);
        view.bind_pointer();
        view.bind_controls(&home);
        view.draw_chips();
        view.add_actions();
        let mover = MovePopover::new(&header_end, Align::End, {
            let weak = Rc::downgrade(&view.0);
            move |folder| {
                if let Some(inner) = weak.upgrade() {
                    let view = LibraryView(inner);
                    view.move_paths(&view.selected_paths(), folder.as_deref());
                }
            }
        });
        view.mover.replace(Some(mover));
        view
    }

    /// `f` as a callback that does not keep the view alive.
    fn call(&self, f: fn(&LibraryView)) -> impl Fn() + 'static {
        let weak = Rc::downgrade(&self.0);
        move || {
            if let Some(inner) = weak.upgrade() {
                f(&LibraryView(inner));
            }
        }
    }

    /// Fill the grid's cells as they come into view, and forget them after.
    fn bind_tiles(&self, factory: &SignalListItemFactory) {
        factory.connect_bind({
            let weak = Rc::downgrade(&self.0);
            move |_, obj| {
                let Some(inner) = weak.upgrade() else { return };
                let Some(list_item) = obj.downcast_ref::<gtk4::ListItem>() else {
                    return;
                };
                let Some(boxed) = list_item.item().and_downcast::<glib::BoxedAnyObject>() else {
                    return;
                };
                let view = LibraryView(inner);
                let slot = boxed.borrow::<Slot>();
                // Cells are reused, so every bind sets these.
                let is_note = matches!(*slot, Slot::Note(_));
                list_item.set_selectable(is_note);
                list_item.set_activatable(is_note);
                list_item.set_focusable(is_note);
                let tile = match &*slot {
                    Slot::Note(tile) => tile,
                    Slot::Fold => {
                        let line = view.new_fold_line();
                        list_item.set_child(Some(&line));
                        return;
                    }
                    Slot::Gap => {
                        let gap = Box::new(Orientation::Horizontal, 0);
                        // Not here: until the grid takes a new cell in, its
                        // only reference is floating, and looking the cell up
                        // from Rust would free it.
                        gap.connect_realize(|gap| set_cell_target(gap, false));
                        list_item.set_child(Some(&gap));
                        return;
                    }
                };
                let pinned = view.shown.borrow().1.contains(&tile.note.path);
                let (child, bound) = note_tile(&tile.note, pinned, list_item.clone());
                apply_tier(&child, &bound, view.tier_of(tile, list_item.position()));
                view.watch_pointer(&child);
                view.make_draggable(&child);
                view.add_context_menu(&child);
                view.tiles.borrow_mut().insert(child.clone(), bound);
                list_item.set_child(Some(&child));
            }
        });
        factory.connect_unbind({
            let weak = Rc::downgrade(&self.0);
            move |_, obj| {
                let Some(list_item) = obj.downcast_ref::<gtk4::ListItem>() else {
                    return;
                };
                if let (Some(inner), Some(child)) = (weak.upgrade(), list_item.child()) {
                    set_cell_target(&child, true);
                    let mut line = inner.fold_line.borrow_mut();
                    if line.as_ref().is_some_and(|l| *l == child) {
                        *line = None;
                    }
                    inner.tiles.borrow_mut().remove(&child);
                    let mut hovered = inner.hovered.borrow_mut();
                    if hovered.as_ref() == Some(&child) {
                        *hovered = None;
                    }
                }
                list_item.set_child(None::<&gtk4::Widget>);
            }
        });
    }

    /// Clicks and drags in the grid.
    fn bind_pointer(&self) {
        self.grid.connect_activate({
            let weak = Rc::downgrade(&self.0);
            move |_, pos| {
                if let Some(inner) = weak.upgrade() {
                    LibraryView(inner).activate(pos);
                }
            }
        });
        self.selection.connect_selection_changed({
            let on = self.call(|v| {
                if !v.deselect_band() {
                    v.update_count();
                }
            });
            move |_, _, _| on()
        });
        // A click is a selection made on purpose, also when it lands on the
        // tile the arrow keys had already selected.
        let click = GestureClick::new();
        click.set_propagation_phase(gtk4::PropagationPhase::Capture);
        click.connect_pressed({
            let on = self.call(|v| {
                v.deliberate.set(true);
                let later = v.clone();
                glib::idle_add_local_once(move || {
                    later.cancel_naming(false);
                    later.update_count();
                });
            });
            let weak = Rc::downgrade(&self.0);
            move |_, _, x, y| {
                // The line is a button, not a note to select.
                let on_line = weak.upgrade().is_some_and(|inner| {
                    let line = inner.fold_line.borrow().clone();
                    let hit = inner.grid.pick(x, y, gtk4::PickFlags::DEFAULT);
                    line.zip(hit)
                        .is_some_and(|(line, hit)| hit.is_ancestor(&line))
                });
                if !on_line {
                    on();
                }
            }
        });
        self.grid.add_controller(click);
        // A drag that starts on a note moves it; only one that starts beside
        // the notes selects. Settled before the press: GTK crashes when this
        // changes while it handles one, so it is done when idle.
        let motion = gtk4::EventControllerMotion::new();
        motion.connect_motion({
            let weak = Rc::downgrade(&self.0);
            move |motion, x, y| {
                let Some(inner) = weak.upgrade() else { return };
                if motion
                    .current_event_state()
                    .contains(ModifierType::BUTTON1_MASK)
                {
                    return;
                }
                let on_note = inner.acts_on_notes()
                    && inner
                        .grid
                        .pick(x, y, gtk4::PickFlags::DEFAULT)
                        .is_some_and(|hit| {
                            let tiles = inner.tiles.borrow();
                            tiles.keys().any(|t| hit == *t || hit.is_ancestor(t))
                        });
                if inner.grid.enables_rubberband() == on_note {
                    let grid = inner.grid.clone();
                    glib::idle_add_local_full(glib::Priority::HIGH, move || {
                        grid.set_enable_rubberband(!on_note);
                        glib::ControlFlow::Break
                    });
                }
            }
        });
        self.grid.add_controller(motion);
    }

    /// The header, the place chips, the selection bar and the preview.
    fn bind_controls(&self, home: &Button) {
        self.search.connect_search_changed({
            let on = self.call(|v| v.refresh());
            move |_| on()
        });
        self.search.connect_stop_search({
            let on = self.call(|v| {
                v.search.set_text("");
                v.focus();
            });
            move |_| on()
        });
        home.connect_clicked({
            let on = self.call(|v| v.go(Location::Top));
            move |_| on()
        });
        // The way out of a folder with the mouse.
        accept_notes(home, {
            let weak = Rc::downgrade(&self.0);
            move |paths| {
                if let Some(inner) = weak.upgrade() {
                    LibraryView(inner).move_paths(&paths, None);
                }
            }
        });
        self.transcripts_chip.connect_clicked({
            let on = self.call(|v| v.toggle(Location::Transcripts));
            move |_| on()
        });
        self.trash_chip.connect_clicked({
            let on = self.call(|v| v.toggle(Location::Trash));
            move |_| on()
        });
        self.sel_move.connect_clicked({
            let on = self.call(|v| v.open_mover());
            move |_| on()
        });
        self.sel_new.connect_clicked({
            let on = self.call(|v| v.open_mover_naming());
            move |_| on()
        });
        self.sel_trash.connect_clicked({
            let on = self.call(|v| v.trash_selected());
            move |_| on()
        });
        self.preview.connect_dismissed({
            let on = self.call(|v| v.close_preview(true));
            move || on()
        });
        // GTK4 has no notifiable width, but a scroller sets its horizontal
        // adjustment's page size to its width on every allocation.
        self.scroll.hadjustment().connect_page_size_notify({
            let on = self.call(|v| v.queue_columns());
            move |_| on()
        });
    }

    /// Keyboard focus on a tile, not just the grid: the first selected one,
    /// else the first, so the first arrow key moves from there. Without notes
    /// it goes to the folder row: the keyboard must always be somewhere.
    pub fn focus(&self) {
        if self.layout.get().first_note().is_none() {
            self.focus_shelf();
            return;
        }
        let bits = self.selection.selection();
        let first = self.layout.get().first_note().unwrap_or(0) as u32;
        let pos = if bits.size() > 0 { bits.nth(0) } else { first };
        self.focus_tile(pos);
    }

    fn focus_tile(&self, pos: u32) {
        // Focus put here by the app counts as the keyboard being used last,
        // wherever the pointer came to rest meanwhile.
        self.pointer_last.set(false);
        self.pointer_at.set(None);
        if pos < self.selection.n_items() {
            // `FOCUS` only moves the grid's focus mark unless focus is
            // already inside it; `grab_focus` then lands on that tile.
            self.grid.scroll_to(pos, gtk4::ListScrollFlags::FOCUS, None);
        }
        self.grid.grab_focus();
    }

    /// Select and focus the tile of `path`. `false` when it is not shown
    /// here. A note the closed fold is hiding opens the fold first.
    pub fn reveal(&self, path: &Path) -> bool {
        self.unfold_for(std::slice::from_ref(&path.to_path_buf()));
        let Some(pos) = self.position_of(path) else {
            return false;
        };
        self.deliberate.set(false);
        self.selection.select_item(pos, true);
        self.focus();
        true
    }

    /// Open the fold when it hides any of `paths`.
    fn unfold_for(&self, paths: &[PathBuf]) {
        let hidden = {
            let folded = self.folded.borrow();
            paths.iter().any(|p| folded.contains(p))
        };
        if hidden {
            self.fold_open.set(true);
            self.refresh();
        }
    }

    /// Open or close the older notes. Focus stays on the line, so the same
    /// key takes it back.
    fn toggle_fold(&self) {
        self.fold_open.set(!self.fold_open.get());
        self.refresh();
        self.focus_fold();
        let layout = self.layout.get();
        if let (Some(first), Some(last)) = (layout.first_older(), layout.last_note()) {
            // Opened at the bottom of the window, they would be out of sight.
            let third_row = (first + 2 * self.columns.get()).min(last);
            self.grid
                .scroll_to(third_row as u32, gtk4::ListScrollFlags::NONE, None);
        }
    }

    /// An arrow key moved from the note at `at` onto the line. A note that
    /// was selected only by arrows landing on it lets go of the selection.
    fn arrive_at_fold(&self, at: usize) {
        self.fold_column.set(self.layout.get().column(at));
        if !self.deliberate.get() && self.selection.selection().size() <= 1 {
            self.selection.unselect_all();
        }
        self.focus_fold();
    }

    fn new_fold_line(&self) -> FoldLine {
        let weak = Rc::downgrade(&self.0);
        let line = FoldLine::new(move || {
            if let Some(inner) = weak.upgrade() {
                LibraryView(inner).toggle_fold();
            }
        });
        line.show(self.fold_open.get(), self.older.get());
        self.fold_line.replace(Some(line.clone()));
        line
    }

    fn focus_fold(&self) {
        let Some(at) = self.layout.get().fold_at() else {
            return;
        };
        self.grid
            .scroll_to(at as u32, gtk4::ListScrollFlags::NONE, None);
        let line = self.fold_line.borrow().clone();
        if let Some(line) = line {
            line.focus_line();
        }
    }

    fn fold_focused(&self) -> bool {
        self.fold_line
            .borrow()
            .as_ref()
            .is_some_and(|line| line.line_focused())
    }

    /// Take the line and the empty cells around it out of the selection:
    /// `Ctrl+A`, `Shift` and dragging select them with the notes. `false`
    /// when none was selected.
    fn deselect_band(&self) -> bool {
        let band = self.layout.get().band();
        let selected = band.clone().any(|p| self.selection.is_selected(p as u32));
        if selected {
            let mask = gtk4::Bitset::new_range(band.start as u32, band.len() as u32);
            self.selection
                .set_selection(&gtk4::Bitset::new_empty(), &mask);
        }
        selected
    }

    /// Grid position of the tile that has keyboard focus, if one has.
    fn focused_position(&self) -> Option<u32> {
        let grid = self.grid.upcast_ref::<gtk4::Widget>();
        let mut widget = self.grid.root()?.focus()?;
        while widget.parent().as_ref() != Some(grid) {
            widget = widget.parent()?;
        }
        let tile = widget.first_child()?;
        let pos = self.tiles.borrow().get(&tile)?.item.position();
        (pos != gtk4::INVALID_LIST_POSITION).then_some(pos)
    }

    fn has_focus_in(&self, widget: &impl IsA<gtk4::Widget>) -> bool {
        let widget = widget.upcast_ref::<gtk4::Widget>();
        widget.has_focus() || widget.focus_child().is_some()
    }

    fn search_focused(&self) -> bool {
        self.has_focus_in(&self.search)
    }

    /// Tiers apply where the order is the user's recent work: the top level
    /// and folders, with no search running.
    fn tiered(&self) -> bool {
        self.acts_on_notes() && self.search.text().trim().is_empty()
    }

    fn tier_of(&self, tile: &Tile, pos: u32) -> Tier {
        if tile.older {
            Tier::TitleOnly
        } else if self.tiered() {
            notataka_core::tier_for(pos as usize, self.columns.get())
        } else {
            Tier::Two
        }
    }

    /// Give every bound tile the tier of the row it is in now. A tile's
    /// position changes without a rebind when notes are added above it.
    fn retier(&self) {
        for (child, bound) in self.tiles.borrow().iter() {
            let pos = bound.item.position();
            let Some(boxed) = bound.item.item().and_downcast::<glib::BoxedAnyObject>() else {
                continue;
            };
            let slot = boxed.borrow::<Slot>();
            if let Some(tile) = slot.tile() {
                apply_tier(child, bound, self.tier_of(tile, pos));
            }
        }
    }

    /// How many tiles the grid puts in a row: measured from a tile's cell
    /// when one is laid out, else worked out the way the grid does.
    fn measure_columns(&self) -> usize {
        let inner = self.grid.width();
        let cell = self
            .tiles
            .borrow()
            .keys()
            .filter_map(|t| t.parent())
            .map(|c| c.width())
            .find(|w| *w > 0);
        let columns = match cell {
            Some(w) => (f64::from(inner) / f64::from(w)).round() as i32,
            None => inner / CELL_WIDTH,
        };
        columns.clamp(1, MAX_COLUMNS as i32) as usize
    }

    /// Re-measure once the grid has its new size. On a change the tiles get
    /// new tiers, and the line needs other empty cells to have its own row.
    fn queue_columns(&self) {
        let view = self.clone();
        glib::idle_add_local_once(move || {
            if view.grid.width() == 0 {
                return;
            }
            let columns = view.measure_columns();
            if columns != view.columns.get() {
                view.columns.set(columns);
                if view.layout.get().fold_at().is_some() {
                    view.refresh();
                } else {
                    view.retier();
                }
            }
        });
    }

    /// Fill the folder row, drawn again when its folders or counts changed.
    fn show_shelf(&self, shelf: Shelf) {
        self.mark_filter();
        // A name being typed is left alone; `end_naming` refreshes.
        if *self.shelf.borrow() == shelf || self.naming.borrow().is_some() {
            return;
        }
        for (button, icon, name, count) in [
            (
                &self.transcripts_chip,
                icons::TRANSCRIPT,
                "Transcripts",
                shelf.1,
            ),
            (
                &self.trash_chip,
                icons::TRASH,
                notataka_core::TRASH_LABEL,
                shelf.2,
            ),
        ] {
            button.set_visible(count.is_some());
            let chip = chip_box(icon);
            chip.append(&Label::new(Some(name)));
            chip.append(&chip_count(count.unwrap_or(0)));
            button.set_child(Some(&chip));
        }
        let was = self.focused_chip();
        self.shelf.replace(shelf);
        self.draw_chips();
        if let Some(name) = was {
            self.focus_chip(name.as_deref());
        }
    }

    /// Mark the chip the notes are filtered to, if any.
    fn mark_filter(&self) {
        let location = self.location.borrow();
        let mark = |widget: &gtk4::Widget, on: bool| {
            if on {
                widget.add_css_class(CHIP_ON);
            } else {
                widget.remove_css_class(CHIP_ON);
            }
        };
        for (i, (name, _)) in self.shelf.borrow().0.iter().enumerate() {
            if let Some(chip) = self.chip_at(i) {
                let on = matches!(&*location, Location::Folder(at) if at == name);
                mark(chip.upcast_ref(), on);
            }
        }
        mark(
            self.transcripts_chip.upcast_ref(),
            *location == Location::Transcripts,
        );
        mark(self.trash_chip.upcast_ref(), *location == Location::Trash);
    }

    /// A chip for each folder in `shelf`, then New folder. Notes can be
    /// dropped on all of them.
    fn draw_chips(&self) {
        let chips = chip_row();
        for (name, count) in &self.shelf.borrow().0 {
            let chip = chip_box(icons::FOLDER);
            chip.append(
                &Label::builder()
                    .label(name)
                    .ellipsize(pango::EllipsizeMode::End)
                    .max_width_chars(24)
                    .build(),
            );
            chip.append(&chip_count(*count));
            accept_notes(&chip, {
                let weak = Rc::downgrade(&self.0);
                let name = name.clone();
                move |paths| {
                    if let Some(inner) = weak.upgrade() {
                        LibraryView(inner).move_paths(&paths, Some(&name));
                    }
                }
            });
            let button = chip_button();
            button.set_child(Some(&chip));
            button.connect_clicked({
                let weak = Rc::downgrade(&self.0);
                let name = name.clone();
                move |_| {
                    if let Some(inner) = weak.upgrade() {
                        LibraryView(inner).toggle(Location::Folder(name.clone()));
                    }
                }
            });
            chips.append(&button);
        }
        let new = chip_box(icons::PLUS);
        new.add_css_class("notataka-chip-new");
        new.append(&Label::new(Some("New folder")));
        accept_notes(&new, {
            let weak = Rc::downgrade(&self.0);
            move |paths| {
                if let Some(inner) = weak.upgrade() {
                    LibraryView(inner).start_naming(paths);
                }
            }
        });
        let button = chip_button();
        button.set_child(Some(&new));
        button.connect_clicked({
            let on = self.call(|v| v.start_naming(Vec::new()));
            move |_| on()
        });
        chips.append(&button);
        self.chips_scroll.set_child(Some(&chips));
        self.chips.replace(chips);
        self.mark_filter();
    }

    /// Turn the New folder chip into a field for the name. `paths` go into
    /// the folder when it is made.
    fn start_naming(&self, paths: Vec<PathBuf>) {
        if self.naming.borrow().is_some() {
            return;
        }
        let at = self.shelf.borrow().0.len();
        let Some(button) = self.chip_at(at) else {
            return;
        };
        let entry = Entry::builder()
            .placeholder_text(match paths.len() {
                0 => "Folder name".to_string(),
                1 => "Folder for this note".to_string(),
                n => format!("Folder for {n} notes"),
            })
            .width_chars(20)
            .has_frame(false)
            .css_classes(["notataka-chip-entry"])
            .build();
        self.naming.replace(Some(paths));
        let chip = chip_box(icons::FOLDER);
        chip.append(&entry);
        {
            let chips = self.chips.borrow();
            chips.append(&chip);
            entry.grab_focus();
            chips.remove(&button);
        }
        entry.connect_activate({
            let weak = Rc::downgrade(&self.0);
            move |entry| {
                if let Some(inner) = weak.upgrade() {
                    LibraryView(inner).name_typed(&entry.text());
                }
            }
        });
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let weak = Rc::downgrade(&self.0);
            move |_, key, _, _| {
                match key {
                    Key::Escape => {
                        if let Some(inner) = weak.upgrade() {
                            LibraryView(inner).cancel_naming(true);
                        }
                    }
                    // The row would take these to move between chips.
                    Key::Up | Key::Down => {}
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        });
        entry.add_controller(keys);
        // Going elsewhere in the window gives up on it. Switching to another
        // window does not.
        let focus = gtk4::EventControllerFocus::new();
        focus.connect_leave({
            let weak = Rc::downgrade(&self.0);
            let entry = entry.downgrade();
            move |_| {
                let (weak, entry) = (weak.clone(), entry.clone());
                glib::idle_add_local_once(move || {
                    let (Some(inner), Some(entry)) = (weak.upgrade(), entry.upgrade()) else {
                        return;
                    };
                    let view = LibraryView(inner);
                    let elsewhere =
                        view.root
                            .root()
                            .and_downcast::<gtk4::Window>()
                            .is_some_and(|w| {
                                w.is_active()
                                    && gtk4::prelude::RootExt::focus(&w)
                                        .is_some_and(|f| !f.is_ancestor(&entry))
                            });
                    if elsewhere {
                        view.cancel_naming(false);
                    }
                });
            }
        });
        entry.add_controller(focus);
    }

    /// Back to the New folder chip.
    fn end_naming(&self) {
        self.naming.replace(None);
        self.draw_chips();
        self.refresh();
    }

    fn cancel_naming(&self, refocus: bool) {
        if self.naming.borrow().is_none() {
            return;
        }
        self.end_naming();
        if refocus {
            self.focus_chip(None);
        }
    }

    /// The chip with keyboard focus: its folder, or `None` for New folder.
    fn focused_chip(&self) -> Option<Option<String>> {
        let folders = &self.shelf.borrow().0;
        let at = (0..=folders.len()).find(|at| self.chip_at(*at).is_some_and(|c| c.has_focus()))?;
        Some(folders.get(at).map(|(name, _)| name.clone()))
    }

    /// The chip of the folder at `at` in the shelf; New folder comes after
    /// the last. `None` for New folder while it is a name field.
    fn chip_at(&self, at: usize) -> Option<Button> {
        let first = self.chips.borrow().first_child();
        std::iter::successors(first, |w| w.next_sibling())
            .nth(at)
            .and_downcast()
    }

    /// Keyboard focus on a folder's chip, or on New folder.
    fn focus_chip(&self, name: Option<&str>) {
        let at = {
            let folders = &self.shelf.borrow().0;
            name.and_then(|name| folders.iter().position(|(n, _)| n == name))
                .unwrap_or(folders.len())
        };
        if let Some(chip) = self.chip_at(at) {
            chip.grab_focus();
        }
    }

    /// Enter in the name field: make the folder, with the waiting notes in
    /// it. A name that cannot be used leaves the field as it is.
    fn name_typed(&self, text: &str) {
        let Some(paths) = self.naming.borrow().clone() else {
            return;
        };
        if text.trim().is_empty() {
            self.cancel_naming(true);
            return;
        }
        let root = self.ctx.borrow().vault.root().to_path_buf();
        if !paths.is_empty() {
            let known = notataka_core::list_folders(&root).unwrap_or_default();
            if notataka_core::name_choices(&known, text).is_empty() {
                self.pill.notice(notataka_core::FOLDER_NAME_HINT);
                return;
            }
            self.end_naming();
            self.move_paths(&paths, Some(text));
            return;
        }
        match notataka_core::create_folder(&root, text) {
            Ok((name, new)) => {
                self.end_naming();
                self.focus_chip(Some(&name));
                if !new {
                    self.pill
                        .notice(&format!("There is already a folder called {name}"));
                }
            }
            Err(err) => self.pill.error(&err.to_string()),
        }
    }

    /// Re-read the vault and update the grid. Only the tiles that changed are
    /// replaced, so scroll position, focus, and selection survive a refresh
    /// on every window focus; a replaced focused tile gets focus back.
    pub fn refresh(&self) {
        let keep: HashSet<PathBuf> = self.selected_paths().into_iter().collect();
        let focused = self
            .focused_position()
            .and_then(|p| tile_at(&self.selection, p).map(|tile| (p as usize, tile)));
        let on_fold = self.fold_focused();
        let query = self.search.text().to_string();
        let searching = !query.trim().is_empty();
        let (location, items) = {
            let ctx = self.ctx.borrow();
            let location = live_location(&ctx.vault, &self.location.borrow());
            let items = library_items(&ctx.vault, &location, &query).unwrap_or_else(|err| {
                // An empty grid alone would read as "no notes".
                self.pill.error(&format!("Could not read the vault: {err}"));
                Vec::new()
            });
            (location, items)
        };
        let pins = Pins::load(&notataka_core::pins_path());
        self.search
            .set_placeholder_text(Some(&notataka_core::search_placeholder(&location)));
        self.location.replace(location.clone());

        let mut shelf: Shelf = (Vec::new(), None, None);
        let mut notes = Vec::new();
        for item in items {
            match item {
                LibraryItem::Folder { name, count } => shelf.0.push((name, count)),
                LibraryItem::Transcripts { count } => shelf.1 = Some(count),
                LibraryItem::Trash { count } => shelf.2 = Some(count),
                LibraryItem::Note(note) => notes.push(note),
            }
        }

        self.show_shelf(shelf);

        // The fold: older notes stay out of the store until it is opened.
        let folding = self.tiered();
        let split = if folding {
            notataka_core::fold_start(&notes, SystemTime::now())
        } else {
            notes.len()
        };
        let older = notes.len() - split;
        let open = self.fold_open.get();
        self.older.set(older);
        self.folded.replace(if open {
            HashSet::new()
        } else {
            notes[split..].iter().map(|n| n.path.clone()).collect()
        });
        if let Some(line) = self.fold_line.borrow().as_ref() {
            line.show(open, older);
        }

        let info = if notes.is_empty() {
            None
        } else if searching {
            Some(notataka_core::match_count_message(notes.len(), &query))
        } else if location == Location::Trash {
            Some(notataka_core::TRASH_KEPT_MESSAGE.to_string())
        } else {
            None
        };
        self.info.set_visible(info.is_some());
        self.info.set_text(info.as_deref().unwrap_or(""));

        let text = if notes.is_empty() {
            Some(if searching {
                "No notes match".to_string()
            } else {
                match &location {
                    Location::Folder(name) => notataka_core::empty_folder_message(name),
                    Location::Top => notataka_core::empty_library_message().to_string(),
                    _ => "Nothing here".to_string(),
                }
            })
        } else {
            None
        };
        // The grid's scroller would take half the height from the message.
        self.scroll.set_visible(text.is_none());
        self.empty.set_visible(text.is_some());
        self.empty.set_text(text.as_deref().unwrap_or(""));

        let place = matches!(location, Location::Trash | Location::Transcripts);
        let shown_older = if open { older } else { 0 };
        let layout = GridLayout::new(split, shown_older, older > 0, self.columns.get());
        let mut slots: Vec<Slot> = notes
            .into_iter()
            .take(split + shown_older)
            .enumerate()
            .map(|(i, note)| {
                Slot::Note(Tile {
                    note,
                    older: i >= split,
                })
            })
            .collect();
        slots.splice(
            split..split,
            layout.band().map(|at| {
                if layout.fold_at() == Some(at) {
                    Slot::Fold
                } else {
                    Slot::Gap
                }
            }),
        );

        // A new location starts from fresh tiles, and new pins redraw the pin
        // marks.
        let splice = {
            let shown = self.shown.borrow();
            if shown.0 == location && shown.1 == pins {
                splice_between(&shown.2, &slots)
            } else {
                Splice {
                    at: 0,
                    remove: shown.2.len(),
                    insert: 0..slots.len(),
                }
            }
        };
        self.layout.set(layout);
        self.shown.replace((location, pins, slots.clone()));
        if !splice.is_noop() {
            let added: Vec<glib::BoxedAnyObject> = slots[splice.insert.clone()]
                .iter()
                .map(|slot| glib::BoxedAnyObject::new(slot.clone()))
                .collect();
            self.store
                .splice(splice.at as u32, splice.remove as u32, &added);
            // One selection change for the whole reselect, not one per tile.
            let selected = gtk4::Bitset::new_empty();
            for i in splice.insert.clone() {
                if slots[i].tile().is_some_and(|t| keep.contains(&t.note.path)) {
                    selected.add(i as u32);
                }
            }
            if !selected.is_empty() {
                let mask = gtk4::Bitset::new_range(splice.at as u32, splice.insert.len() as u32);
                self.selection.set_selection(&selected, &mask);
            }
            if let Some((old, tile)) = focused {
                let replaced = (splice.at..splice.at + splice.remove).contains(&old);
                if replaced || self.focused_position().is_none() {
                    let pos = slots
                        .iter()
                        .position(|s| s.is_note_at(&tile.note.path))
                        .or_else(|| layout.nearest_note(old));
                    match pos {
                        Some(pos) => self.focus_tile(pos as u32),
                        None => self.focus_shelf(),
                    }
                }
            } else if on_fold && !self.fold_focused() {
                self.focus_fold();
            }
        }
        // A previewed note that is gone takes its preview with it.
        let gone = self
            .previewing
            .borrow()
            .as_ref()
            .is_some_and(|path| !slots.iter().any(|s| s.is_note_at(path)));
        if gone {
            self.close_preview(false);
        }
        self.retier();
        self.queue_columns();
        self.update_count_at(place);
    }

    /// Selected notes, in grid order.
    fn selected_notes(&self) -> Vec<Note> {
        let bits = self.selection.selection();
        (0..bits.size())
            .filter_map(|i| tile_at(&self.selection, bits.nth(i as u32)))
            .map(|t| t.note)
            .collect()
    }

    /// Paths of the selected notes, in grid order.
    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected_notes().into_iter().map(|n| n.path).collect()
    }

    /// The notes the selection bar shows as selected; `None` when it does not
    /// show, as for the tile the arrow keys happen to be on.
    pub fn selection_for_export(&self) -> Option<Vec<PathBuf>> {
        self.selbar.get_visible().then(|| self.selected_paths())
    }

    pub fn say_exported(&self, message: &str, ok: bool) {
        if ok {
            self.pill.notice(message);
        } else {
            self.pill.error(message);
        }
    }

    pub fn downgrade(&self) -> WeakLibraryView {
        WeakLibraryView(Rc::downgrade(&self.0))
    }

    /// Select exactly the notes at `paths`, in one selection change.
    fn select_paths(&self, paths: &[PathBuf]) {
        self.unfold_for(paths);
        let wanted: HashSet<&PathBuf> = paths.iter().collect();
        let selected = gtk4::Bitset::new_empty();
        for (pos, slot) in self.shown.borrow().2.iter().enumerate() {
            if slot.tile().is_some_and(|t| wanted.contains(&t.note.path)) {
                selected.add(pos as u32);
            }
        }
        let n = self.selection.n_items();
        self.selection
            .set_selection(&selected, &gtk4::Bitset::new_range(0, n));
    }

    fn trash_selected(&self) {
        if !self.acts_on_notes() {
            return;
        }
        let notes = self.selected_notes();
        if notes.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = notes.iter().map(|n| n.path.clone()).collect();
        let (trashed, busy) = {
            let mut ctx = self.ctx.borrow_mut();
            let busy = crate::note_ops::busy_among(&ctx, &paths, None);
            let free: Vec<PathBuf> = paths
                .iter()
                .filter(|p| !busy.contains(p))
                .cloned()
                .collect();
            let trashed =
                crate::note_ops::trash_notes(&mut ctx, &notataka_core::pins_path(), &free);
            (trashed, busy)
        };
        let title = notes
            .iter()
            .find(|n| trashed.iter().any(|t| t.from == n.path))
            .map(|n| n.title.clone())
            .unwrap_or_default();
        let from: Vec<PathBuf> = trashed.iter().map(|t| t.from.clone()).collect();
        (self.hooks.trashed)(&from);
        self.refresh();
        let message = notataka_core::library_trash_message(trashed.len(), &title, busy.len());
        if trashed.is_empty() {
            if busy.is_empty() {
                self.pill.error(&message);
            } else {
                self.pill.notice(&message);
            }
            return;
        }
        self.offer_undo(&message, trashed);
    }

    /// "Moved to trash" with an Undo that restores and selects the notes.
    pub fn offer_undo(&self, message: &str, trashed: Vec<crate::note_ops::Trashed>) {
        self.pill.show(message, {
            let weak = Rc::downgrade(&self.0);
            move || {
                let Some(inner) = weak.upgrade() else { return };
                let view = LibraryView(inner);
                let restored = crate::note_ops::restore_notes(
                    &view.ctx.borrow(),
                    &notataka_core::pins_path(),
                    &trashed,
                );
                view.refresh();
                view.select_paths(&restored);
            }
        });
    }

    pub fn focus_search(&self) {
        self.search.grab_focus();
    }

    fn open_mover(&self) {
        self.with_mover(MovePopover::open);
    }

    /// Name a new folder for the selected notes.
    fn open_mover_naming(&self) {
        self.with_mover(MovePopover::open_naming);
    }

    fn with_mover(&self, open: fn(&MovePopover, &[String])) {
        if !self.acts_on_notes() || self.selected_paths().is_empty() {
            return;
        }
        let folders =
            notataka_core::list_folders(self.ctx.borrow().vault.root()).unwrap_or_default();
        if let Some(mover) = self.mover.borrow().as_ref() {
            open(mover, &folders);
        }
    }

    /// Where the tile `widget` is in the grid now.
    fn position_of_tile(&self, widget: &gtk4::Widget) -> Option<u32> {
        let pos = self.tiles.borrow().get(widget)?.item.position();
        (pos != gtk4::INVALID_LIST_POSITION).then_some(pos)
    }

    /// Let a tile be dragged onto a folder: alone, or with the rest of the
    /// selection when it is part of it.
    fn make_draggable(&self, tile: &gtk4::Widget) {
        let source = DragSource::builder().actions(DragAction::MOVE).build();
        let carried: Rc<RefCell<Option<Label>>> = Rc::default();
        source.connect_drag_begin({
            let carried = carried.clone();
            move |_, drag| {
                if let Ok(icon) = gtk4::DragIcon::for_drag(drag).downcast::<gtk4::DragIcon>() {
                    icon.set_child(carried.take().as_ref());
                }
            }
        });
        source.connect_prepare({
            let weak = Rc::downgrade(&self.0);
            let tile = tile.downgrade();
            move |_, _, _| {
                let view = LibraryView(weak.upgrade()?);
                if !view.acts_on_notes() {
                    return None;
                }
                let pos = view.position_of_tile(&tile.upgrade()?)?;
                let note = tile_at(&view.selection, pos)?.note;
                let paths: Dragged = if view.selection.is_selected(pos) {
                    view.selected_paths()
                } else {
                    vec![note.path]
                };
                // A small label, so the folders stay in sight.
                let text = match paths.len() {
                    1 => note.title,
                    n => format!("{n} notes"),
                };
                let label = Label::builder()
                    .label(text)
                    .css_classes(["notataka-drag"])
                    .ellipsize(pango::EllipsizeMode::End)
                    .max_width_chars(28)
                    .build();
                carried.replace(Some(label));
                Some(gtk4::gdk::ContentProvider::for_value(
                    &glib::BoxedAnyObject::new(paths).to_value(),
                ))
            }
        });
        tile.add_controller(source);
    }

    /// Right-click on a tile: open, pin, move or trash it, or the selection
    /// it is part of.
    fn add_context_menu(&self, tile: &gtk4::Widget) {
        let click = GestureClick::builder()
            .button(gtk4::gdk::BUTTON_SECONDARY)
            .build();
        click.connect_pressed({
            let weak = Rc::downgrade(&self.0);
            let tile = tile.downgrade();
            move |click, _, x, y| {
                let (Some(inner), Some(tile)) = (weak.upgrade(), tile.upgrade()) else {
                    return;
                };
                let view = LibraryView(inner);
                let Some(pos) = view.position_of_tile(&tile) else {
                    return;
                };
                if !view.acts_on_notes() {
                    return;
                }
                click.set_state(gtk4::EventSequenceState::Claimed);
                let point = gtk4::graphene::Point::new(x as f32, y as f32);
                let at = tile.compute_point(&view.root, &point);
                if !view.selection.is_selected(pos) {
                    view.deliberate.set(true);
                    view.go_to_note(pos, false);
                }
                if let Some(at) = at {
                    view.show_context(at.x() as i32, at.y() as i32);
                }
            }
        });
        tile.add_controller(click);
    }

    /// The menu for the selected notes, at a place in `root`.
    fn show_context(&self, x: i32, y: i32) {
        let notes = self.selected_notes();
        let folders =
            notataka_core::list_folders(self.ctx.borrow().vault.root()).unwrap_or_default();
        // Where every one of them already is, is nowhere to move them.
        let here = |folder: Option<&str>| notes.iter().all(|n| n.folder.as_deref() == folder);
        let places = gio::Menu::new();
        let add = |label: &str, folder: Option<&str>| {
            if here(folder) {
                return;
            }
            // A lone underscore would mark a shortcut letter.
            let item = gio::MenuItem::new(Some(&label.replace('_', "__")), None);
            item.set_action_and_target_value(
                Some("library.move-to"),
                Some(&folder.unwrap_or("").to_variant()),
            );
            places.append_item(&item);
        };
        for name in &folders {
            add(name, Some(name));
        }
        add(notataka_core::NO_FOLDER_LABEL, None);
        let new = gio::Menu::new();
        new.append(
            Some(&notataka_core::new_folder_with_message(notes.len())),
            Some("library.new-folder"),
        );
        let menu = gio::Menu::new();
        if let [note] = notes.as_slice() {
            let one = gio::Menu::new();
            one.append(Some("Open"), Some("library.open"));
            let pinned = Pins::load(&notataka_core::pins_path()).contains(&note.path);
            let pin = if pinned { "Unpin" } else { "Pin" };
            one.append(Some(pin), Some("library.pin"));
            menu.append_section(None, &one);
        }
        if places.n_items() > 0 {
            menu.append_section(Some("Move to"), &places);
        }
        menu.append_section(None, &new);
        let trash = gio::Menu::new();
        trash.append(Some("Move to trash"), Some("library.trash"));
        menu.append_section(None, &trash);
        self.context.set_menu_model(Some(&menu));
        self.context
            .set_pointing_to(Some(&gtk4::gdk::Rectangle::new(x, y, 1, 1)));
        self.context.popup();
    }

    /// What the right-click menu runs.
    fn add_actions(&self) {
        let group = gio::SimpleActionGroup::new();
        let move_to = gio::SimpleAction::new("move-to", Some(glib::VariantTy::STRING));
        move_to.connect_activate({
            let weak = Rc::downgrade(&self.0);
            move |_, folder| {
                let (Some(inner), Some(folder)) =
                    (weak.upgrade(), folder.and_then(|f| f.get::<String>()))
                else {
                    return;
                };
                let view = LibraryView(inner);
                let folder = (!folder.is_empty()).then_some(folder);
                view.move_paths(&view.selected_paths(), folder.as_deref());
            }
        });
        group.add_action(&move_to);
        type Run = fn(&LibraryView);
        let plain: [(&str, Run); 4] = [
            ("open", |v| {
                let bits = v.selection.selection();
                if bits.size() == 1 {
                    v.activate(bits.nth(0));
                }
            }),
            ("pin", LibraryView::toggle_pin),
            ("trash", LibraryView::trash_selected),
            ("new-folder", LibraryView::open_mover_naming),
        ];
        for (name, run) in plain {
            let action = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(&self.0);
            action.connect_activate(move |_, _| {
                // Once the menu has closed and given the focus back.
                let weak = weak.clone();
                glib::idle_add_local_once(move || {
                    if let Some(inner) = weak.upgrade() {
                        run(&LibraryView(inner));
                    }
                });
            });
            group.add_action(&action);
        }
        self.root.insert_action_group("library", Some(&group));
    }

    /// Move notes into `folder` (`None` takes them out of theirs), making the
    /// folder when there is none by that name, and offer Undo.
    fn move_paths(&self, paths: &[PathBuf], folder: Option<&str>) {
        let root = self.ctx.borrow().vault.root().to_path_buf();
        let paths: Vec<PathBuf> = paths.iter().filter(|p| p.exists()).cloned().collect();
        if paths.is_empty() {
            return;
        }
        let (folder, new) = match folder.map(|f| notataka_core::create_folder(&root, f)) {
            None => (None, false),
            Some(Ok((name, new))) => (Some(name), new),
            Some(Err(err)) => {
                self.pill.error(&format!("Could not move: {err}"));
                return;
            }
        };
        let (there, paths): (Vec<PathBuf>, Vec<PathBuf>) = paths
            .into_iter()
            .partition(|p| notataka_core::folder_of(&root, p) == folder);
        if paths.is_empty() {
            self.pill.notice(&notataka_core::already_there_message(
                there.len(),
                folder.as_deref(),
            ));
            return;
        }
        let (outcome, busy) = {
            let mut ctx = self.ctx.borrow_mut();
            let busy = crate::note_ops::busy_among(&ctx, &paths, None);
            let free: Vec<PathBuf> = paths
                .iter()
                .filter(|p| !busy.contains(p))
                .cloned()
                .collect();
            let outcome = crate::note_ops::move_notes(
                &mut ctx,
                &notataka_core::pins_path(),
                &free,
                folder.as_deref(),
                None,
            );
            (outcome, busy.len())
        };
        let title = outcome
            .moved
            .first()
            .and_then(|(from, _)| {
                let shown = self.shown.borrow();
                let tile = shown.2.iter().filter_map(Slot::tile);
                tile.map(|t| &t.note)
                    .find(|n| n.path == *from)
                    .map(|n| n.title.clone())
            })
            .unwrap_or_else(|| "1 note".to_string());
        // Gone again when nothing went in, or on Undo.
        let made = folder.as_ref().filter(|_| new).map(|f| root.join(f));
        if let (Some(dir), true) = (&made, outcome.moved.is_empty()) {
            let _ = std::fs::remove_dir(dir);
        }
        (self.hooks.moved)(&outcome.moved);
        self.refresh();
        let dests: Vec<PathBuf> = outcome.moved.iter().map(|(_, to)| to.clone()).collect();
        self.select_paths(&dests);
        self.focus();

        let count = outcome.moved.len();
        let failed = outcome.failure.is_some();
        let failure = outcome.failure.map(|r| format!("Could not move: {r}"));
        let message = match (count, busy, failure) {
            (0, 0, Some(failure)) => failure,
            (_, _, Some(failure)) => format!(
                "{} \u{b7} {failure}",
                notataka_core::move_message(count, &title, folder.as_deref(), busy)
            ),
            _ => notataka_core::move_message(count, &title, folder.as_deref(), busy),
        };
        if count == 0 {
            if failed {
                self.pill.error(&message);
            } else {
                self.pill.notice(&message);
            }
            return;
        }
        self.pill.show(&message, {
            let weak = Rc::downgrade(&self.0);
            move || {
                if let Some(inner) = weak.upgrade() {
                    LibraryView(inner).undo_move(&outcome.moved, made.as_deref());
                }
            }
        });
    }

    /// Put moved notes back, and remove the folder the move made if that
    /// leaves it empty.
    fn undo_move(&self, moved: &[(PathBuf, PathBuf)], made: Option<&Path>) {
        let (back, busy) = {
            let mut ctx = self.ctx.borrow_mut();
            let now: Vec<PathBuf> = moved.iter().map(|(_, to)| to.clone()).collect();
            let busy = crate::note_ops::busy_among(&ctx, &now, None);
            let free: Vec<(PathBuf, PathBuf)> = moved
                .iter()
                .filter(|(_, to)| !busy.contains(to))
                .cloned()
                .collect();
            let back = crate::note_ops::undo_moves(&mut ctx, &notataka_core::pins_path(), &free);
            (back, busy.len())
        };
        if let Some(dir) = made {
            // Only ever removes an empty directory.
            let _ = std::fs::remove_dir(dir);
        }
        (self.hooks.moved)(&back.moved);
        self.refresh();
        let paths: Vec<PathBuf> = back.moved.iter().map(|(_, to)| to.clone()).collect();
        self.select_paths(&paths);
        self.focus();
        if let Some(reason) = &back.failure {
            self.pill.error(&format!("Could not move: {reason}"));
        } else if busy > 0 {
            self.pill.notice(&notataka_core::busy_left_message(busy));
        }
    }

    fn toggle_pin(&self) {
        if !self.acts_on_notes() {
            return;
        }
        let paths = self.selected_paths();
        let [path] = paths.as_slice() else {
            self.pill.notice("Select one note to pin");
            return;
        };
        let (message, changed) = crate::note_ops::toggle_pin(&notataka_core::pins_path(), path);
        if changed {
            self.pill.notice(&message);
            self.refresh();
        } else {
            self.pill.error(&message);
        }
    }

    fn update_count(&self) {
        let place = matches!(
            *self.location.borrow(),
            Location::Trash | Location::Transcripts
        );
        self.update_count_at(place);
    }

    /// The bottom edge: the selection bar for a selection made on purpose,
    /// else the key strip for where the Library is (`place`: the
    /// trash or Transcripts).
    fn update_count_at(&self, place: bool) {
        let n = self.selection.selection().size() as usize;
        if n == 0 {
            self.deliberate.set(false);
        }
        // Nothing can be done to a selection in the trash or
        // Transcripts, so no bar offers it.
        let bar = !place && notataka_core::selection_bar_shown(n, self.deliberate.get());
        self.selbar.set_visible(bar);
        self.hints.set_visible(!bar && !place);
        self.place_hints.set_visible(!bar && place);
        self.sel_count
            .set_text(&notataka_core::selection_message(n));
        self.sel_move.set_visible(!place);
        self.sel_new.set_visible(!place);
        self.sel_new
            .set_label(&notataka_core::new_folder_with_message(n));
        self.sel_trash.set_visible(!place);
    }

    /// A chip's click: filter to its notes, or show all again when it is the
    /// filter already.
    fn toggle(&self, location: Location) {
        let on = *self.location.borrow() == location;
        self.go(if on { Location::Top } else { location });
    }

    /// Show the notes of `location`. The keyboard stays in the folder row when
    /// it is there; `Down` takes it to the notes.
    fn go(&self, location: Location) {
        let in_row = self.has_focus_in(&self.folders_row);
        self.close_preview(false);
        self.fold_open.set(false);
        self.location.replace(location);
        if self.search.text().is_empty() {
            self.refresh();
        } else {
            // Clearing the entry refreshes through `search-changed`.
            self.search.set_text("");
        }
        if !in_row || !self.has_focus_in(&self.folders_row) {
            self.focus();
        }
    }

    fn activate(&self, pos: u32) {
        let Some(tile) = tile_at(&self.selection, pos) else {
            return;
        };
        let path = tile.note.path;
        let open = match *self.location.borrow() {
            Location::Trash => Open::Trashed(path),
            Location::Transcripts => Open::Transcript(path),
            _ => Open::Note(path),
        };
        (self.hooks.open)(open);
    }

    /// Remember the tile under the pointer, for Space.
    fn watch_pointer(&self, tile: &gtk4::Widget) {
        let motion = gtk4::EventControllerMotion::new();
        let weak = Rc::downgrade(&self.0);
        motion.connect_enter({
            let weak = weak.clone();
            let tile = tile.downgrade();
            move |_, _, _| {
                if let (Some(inner), Some(tile)) = (weak.upgrade(), tile.upgrade()) {
                    inner.hovered.replace(Some(tile));
                }
            }
        });
        motion.connect_motion({
            let weak = weak.clone();
            let tile = tile.downgrade();
            move |_, x, y| {
                let (Some(inner), Some(tile)) = (weak.upgrade(), tile.upgrade()) else {
                    return;
                };
                // A motion event also arrives when the content under a still
                // pointer changes; only a new place in the window is the
                // pointer being used.
                let point = gtk4::graphene::Point::new(x as f32, y as f32);
                let Some(at) = tile.compute_point(&inner.overlay, &point) else {
                    return;
                };
                let at = (at.x().round() as i32, at.y().round() as i32);
                let was = inner.pointer_at.replace(Some(at));
                if was.is_some_and(|was| was != at) {
                    inner.pointer_last.set(true);
                }
            }
        });
        motion.connect_leave({
            let tile = tile.downgrade();
            move |_| {
                if let (Some(inner), Some(tile)) = (weak.upgrade(), tile.upgrade()) {
                    let mut hovered = inner.hovered.borrow_mut();
                    if hovered.as_ref() == Some(&tile) {
                        *hovered = None;
                    }
                }
            }
        });
        tile.add_controller(motion);
    }

    /// The note Space previews: the one under the pointer when the pointer
    /// moved last, else the one with keyboard focus.
    fn preview_target(&self) -> Option<u32> {
        if self.pointer_last.get() {
            let hovered = self.hovered.borrow().clone();
            let pos = hovered
                .and_then(|tile| self.tiles.borrow().get(&tile).map(|b| b.item.position()))
                .filter(|p| *p != gtk4::INVALID_LIST_POSITION);
            if pos.is_some() {
                return pos;
            }
        }
        self.focused_position()
    }

    /// Where the note at `path` is in the grid now.
    fn position_of(&self, path: &Path) -> Option<u32> {
        let shown = self.shown.borrow();
        let pos = shown.2.iter().position(|slot| slot.is_note_at(path))?;
        Some(pos as u32)
    }

    /// Show the note at `pos` in the preview. `false` when it has none or
    /// its file cannot be read.
    fn show_preview(&self, pos: u32) -> bool {
        let Some(tile) = tile_at(&self.selection, pos) else {
            return false;
        };
        let note = tile.note;
        let text = match std::fs::read_to_string(&note.path) {
            Ok(text) => text,
            Err(err) => {
                eprintln!("notataka: cannot read {}: {err}", note.path.display());
                self.pill.error("Could not read that note");
                return false;
            }
        };
        let date = notataka_core::row_date(note.modified, chrono::Local::now());
        let meta = match &note.folder {
            Some(folder) => format!("{folder} \u{b7} edited {date}"),
            None => format!("edited {date}"),
        };
        self.preview.show(
            &note.title,
            &meta,
            crate::preview::body_under_title(&text, &note.title),
            self.overlay.width(),
            self.overlay.height(),
        );
        self.previewing.replace(Some(note.path));
        self.land_on(pos);
        true
    }

    /// Focus the tile at `pos`, like an arrow key landing there: it is
    /// selected too, unless that would drop a selection made on purpose.
    fn land_on(&self, pos: u32) {
        if self.selection.selection().size() <= 1 && !self.selection.is_selected(pos) {
            self.deliberate.set(false);
            self.selection.select_item(pos, true);
        }
        self.focus_tile(pos);
    }

    /// Hide the preview; `refocus` puts keyboard focus on the previewed tile.
    fn close_preview(&self, refocus: bool) {
        let was = self.previewing.take();
        if !self.preview.is_open() {
            return;
        }
        self.preview.hide();
        if let (true, Some(pos)) = (refocus, was.and_then(|path| self.position_of(&path))) {
            self.land_on(pos);
        }
    }

    /// Close the Space preview, if it is open, and focus its tile.
    pub fn dismiss_preview(&self) {
        self.close_preview(true);
    }

    /// Keys while the preview is open. Arrows move through the grid behind it
    /// and the preview follows; every other key is swallowed.
    fn preview_key(&self, key: Key) {
        let path = self.previewing.borrow().clone();
        match key {
            Key::space | Key::Escape => self.close_preview(true),
            Key::Return | Key::KP_Enter => {
                let pos = path.and_then(|path| self.position_of(&path));
                self.close_preview(false);
                if let Some(pos) = pos {
                    self.activate(pos);
                }
            }
            Key::Left | Key::Right | Key::Up | Key::Down => {
                let Some(at) = path.and_then(|path| self.position_of(&path)) else {
                    return;
                };
                let next = arrow_step(key).and_then(|s| self.layout.get().step(at as usize, s));
                if let Some(next) = next {
                    self.show_preview(next as u32);
                }
            }
            _ => self.preview.scroll(key),
        }
    }

    pub fn key_capture(&self, key: Key, state: ModifierType) -> glib::Propagation {
        use glib::Propagation::{Proceed, Stop};
        let ctrl = state.contains(ModifierType::CONTROL_MASK);
        let shift = state.contains(ModifierType::SHIFT_MASK);
        let alt = state.contains(ModifierType::ALT_MASK);
        if self.preview.is_open() {
            if !ctrl {
                self.preview_key(key);
                return Stop;
            }
            // A chord is for the Library: it closes the preview and runs.
            self.dismiss_preview();
        }
        if key != Key::space {
            // Space previews what was used last, pointer or keyboard.
            self.pointer_last.set(false);
        }
        if ctrl && !shift && matches!(key, Key::n | Key::N) {
            let location = self.location.borrow().clone();
            if !matches!(location, Location::Trash | Location::Transcripts) {
                (self.hooks.open)(Open::New(new_note_folder(&location)));
            }
            return Stop;
        }
        if ctrl && !shift && matches!(key, Key::z | Key::Z) && self.pill.undo_by_key() {
            return Stop;
        }
        if ctrl && shift && matches!(key, Key::F | Key::f) {
            self.search.grab_focus();
            return Stop;
        }
        if ctrl && shift && matches!(key, Key::M | Key::m) {
            self.open_mover();
            return Stop;
        }
        if ctrl && shift && key == Key::BackSpace {
            self.trash_selected();
            return Stop;
        }
        if ctrl && shift && matches!(key, Key::P | Key::p) {
            self.toggle_pin();
            return Stop;
        }
        if ctrl && key == Key::space {
            // GTK toggles the focused tile's selection.
            self.deliberate.set(true);
            return Proceed;
        }
        if ctrl || alt || self.search_focused() {
            return Proceed;
        }
        let in_grid = self.focused_position();
        let moving = matches!(
            key,
            Key::Up
                | Key::Down
                | Key::Left
                | Key::Right
                | Key::Home
                | Key::End
                | Key::Page_Up
                | Key::Page_Down
        );
        if let Some(pos) = in_grid {
            if key == Key::space {
                if let Some(target) = self.preview_target() {
                    self.show_preview(target);
                }
                return Stop;
            }
            if moving && !shift {
                // The tile an arrow key lands on is selected, but not on
                // purpose: no selection bar for it.
                self.deliberate.set(false);
                self.update_count();
                let columns = self.columns.get().max(1) as u32;
                if key == Key::Up && pos < columns {
                    self.focus_shelf();
                    return Stop;
                }
            }
            if moving && self.move_past_line(pos, key, shift) {
                return Stop;
            }
            return Proceed;
        }
        // What had the keyboard is gone, as when the last note of a folder is.
        if moving && self.root.root().is_some_and(|root| root.focus().is_none()) {
            self.focus();
            return Stop;
        }
        if self.has_focus_in(&self.folders_row) && self.naming.borrow().is_none() {
            // GTK shows the ring only after a key it handled itself.
            if let (true, Some(window)) = (moving, self.root.root().and_downcast::<gtk4::Window>())
            {
                window.set_focus_visible(true);
            }
            match key {
                Key::Down => {
                    self.focus();
                    return Stop;
                }
                Key::Left | Key::Right => {
                    self.step_shelf(key == Key::Right);
                    return Stop;
                }
                _ => {}
            }
        }
        if self.fold_focused() {
            let layout = self.layout.get();
            let column = self.fold_column.get();
            let to = match key {
                Key::Up | Key::Page_Up => layout.above_fold(column),
                Key::Down | Key::Page_Down => layout.below_fold(column),
                Key::Home => layout.first_note(),
                Key::End => layout.last_note(),
                // Not left to the button, which waits a moment before it acts.
                Key::Left | Key::Right | Key::space | Key::Return | Key::KP_Enter => {
                    self.toggle_fold();
                    return Stop;
                }
                _ => return Proceed,
            };
            if let Some(to) = to {
                self.go_to_note(to as u32, false);
            }
            return Stop;
        }
        Proceed
    }

    /// Select and focus the note at `pos`; `extend` selects up to it.
    fn go_to_note(&self, pos: u32, extend: bool) {
        // The grid's own action, not the model: it is what keeps the place
        // Shift extends from.
        let args = (pos, false, extend).to_variant();
        if let Err(err) = self.grid.activate_action("list.select-item", Some(&args)) {
            eprintln!("notataka: cannot select a note: {err}");
        }
        self.focus_tile(pos);
    }

    /// Moves the grid would end on the line or an empty cell beside it.
    /// `false` leaves the key to GTK.
    fn move_past_line(&self, pos: u32, key: Key, extend: bool) -> bool {
        let layout = self.layout.get();
        if layout.fold_at().is_none() {
            return false;
        }
        let at = pos as usize;
        let band = layout.band();
        let Some(step) = arrow_step(key) else {
            match key {
                Key::Home | Key::End => {
                    let to = if key == Key::Home {
                        layout.first_note()
                    } else {
                        layout.last_note()
                    };
                    if let Some(to) = to {
                        self.go_to_note(to as u32, extend);
                    }
                    return true;
                }
                _ => {
                    // How far a page goes is GTK's to know. When it ended on
                    // an empty cell, focus is where it was: cross the line.
                    let view = self.clone();
                    glib::idle_add_local_once(move || {
                        if view.focused_position() != Some(pos) || view.layout.get() != layout {
                            return;
                        }
                        let to = match key {
                            Key::Page_Down if at < band.start => {
                                layout.first_older().or(layout.last_note())
                            }
                            Key::Page_Up if at >= band.end => {
                                band.start.checked_sub(1).or(layout.first_note())
                            }
                            _ => None,
                        };
                        if let Some(to) = to {
                            view.go_to_note(to as u32, extend);
                        }
                    });
                    return false;
                }
            }
        };
        let landing = if extend {
            layout.step(at, step).map(Landing::Note)
        } else {
            layout.arrow(at, step)
        };
        match landing {
            Some(Landing::Fold) => self.arrive_at_fold(at),
            Some(Landing::Note(to)) => {
                // Inside one part of the grid GTK does the same by itself,
                // but for `Down` into the short last row before the line.
                let columns = self.columns.get();
                let plain = match step {
                    Step::Left | Step::Right => at.abs_diff(to) == 1,
                    Step::Up | Step::Down => at.abs_diff(to) == columns,
                };
                if plain {
                    return false;
                }
                self.go_to_note(to as u32, extend);
            }
            // Nothing past a closed line.
            None => return at < band.start && matches!(step, Step::Right | Step::Down),
        }
        true
    }

    /// Keyboard focus on the chip the notes are filtered to, else the first.
    fn focus_shelf(&self) {
        match &*self.location.borrow() {
            Location::Transcripts => self.transcripts_chip.grab_focus(),
            Location::Trash => self.trash_chip.grab_focus(),
            Location::Folder(name) => {
                self.focus_chip(Some(name));
                true
            }
            // New folder is always there, so there is a first chip.
            Location::Top => self.chip_at(0).is_some_and(|chip| chip.grab_focus()),
        };
    }

    /// Focus the next or previous chip in the row and show its notes; stays
    /// put at either end. New folder leaves the notes as they are.
    fn step_shelf(&self, forward: bool) {
        self.folders_row.child_focus(if forward {
            gtk4::DirectionType::TabForward
        } else {
            gtk4::DirectionType::TabBackward
        });
        let location = if self.transcripts_chip.has_focus() {
            Location::Transcripts
        } else if self.trash_chip.has_focus() {
            Location::Trash
        } else if let Some(Some(name)) = self.focused_chip() {
            Location::Folder(name)
        } else {
            return;
        };
        if *self.location.borrow() != location {
            self.go(location);
        }
    }

    pub fn key_bubble(&self, key: Key, state: ModifierType) -> glib::Propagation {
        use glib::Propagation::{Proceed, Stop};
        let ctrl = state.contains(ModifierType::CONTROL_MASK);
        let alt = state.contains(ModifierType::ALT_MASK);
        if ctrl {
            return Proceed;
        }
        let at_top = *self.location.borrow() == Location::Top;
        match key {
            Key::slash if !self.search_focused() => {
                self.search.grab_focus();
                Stop
            }
            // Plain Delete trashes the selection, as in a file manager. In
            // the search entry it still deletes text.
            Key::Delete | Key::KP_Delete if !self.search_focused() && !alt => {
                self.trash_selected();
                Stop
            }
            Key::BackSpace if !self.search_focused() && !at_top => {
                self.go(Location::Top);
                Stop
            }
            Key::Escape => {
                if self.selection.selection().size() > 0 {
                    self.selection.unselect_all();
                } else if !self.search.text().is_empty() {
                    self.search.set_text("");
                } else if !at_top {
                    self.go(Location::Top);
                } else {
                    return Proceed;
                }
                Stop
            }
            _ => Proceed,
        }
    }
}

fn arrow_step(key: Key) -> Option<Step> {
    match key {
        Key::Left => Some(Step::Left),
        Key::Right => Some(Step::Right),
        Key::Up => Some(Step::Up),
        Key::Down => Some(Step::Down),
        _ => None,
    }
}

/// Show what `tier` shows: so many lines of body text, or for `TitleOnly`
/// just the title with the date beside it.
fn apply_tier(tile: &gtk4::Widget, bound: &Bound, tier: Tier) {
    let title_only = tier == Tier::TitleOnly;
    bound.body.set_visible(!title_only);
    bound.meta.set_visible(!title_only);
    bound.date_inline.set_visible(title_only);
    if !title_only {
        bound.body.set_lines(tier.lines());
    }
    tile.set_size_request(TILE_WIDTH, tile_height(tier));
}

/// One note tile and the parts of it a tier changes. Every
/// label is plain text (`label`), never markup: titles and previews are the
/// user's own text.
fn note_tile(note: &Note, pinned: bool, item: gtk4::ListItem) -> (gtk4::Widget, Bound) {
    let col = Box::new(Orientation::Vertical, 3);
    col.add_css_class("notataka-tile");

    let date = notataka_core::row_date(note.modified, chrono::Local::now());
    let head = Box::new(Orientation::Horizontal, 6);
    if pinned {
        head.append(
            &Image::builder()
                .icon_name(icons::PIN)
                .pixel_size(icons::PIXEL_SIZE)
                .css_classes(["notataka-pin"])
                .build(),
        );
    }
    head.append(
        &Label::builder()
            .label(&note.title)
            .css_classes(["notataka-tile-title"])
            .halign(Align::Start)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::End)
            .build(),
    );
    let date_inline = Label::builder()
        .label(&date)
        .css_classes(["notataka-meta", "notataka-date"])
        .visible(false)
        .build();
    head.append(&date_inline);

    let body = Label::builder()
        .label(&note.preview)
        .css_classes(["notataka-snippet"])
        // Fill, not Start: a wrapping label at Start gets its natural width,
        // which GTK makes narrower than the tile, so short text broke early.
        .xalign(0.0)
        .yalign(0.0)
        .vexpand(true)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .lines(2)
        .ellipsize(pango::EllipsizeMode::End)
        .build();

    let meta = Box::new(Orientation::Horizontal, 8);
    let mut where_when = date;
    if let Some(folder) = &note.folder {
        where_when = format!("{where_when} \u{b7} {folder}");
    }
    meta.append(
        &Label::builder()
            .label(where_when)
            .css_classes(["notataka-meta", "notataka-date"])
            .ellipsize(pango::EllipsizeMode::End)
            .build(),
    );
    if note.raw {
        meta.append(
            &Label::builder()
                .label("raw")
                .css_classes(["notataka-raw"])
                .build(),
        );
    }

    col.append(&head);
    col.append(&body);
    col.append(&meta);
    (
        col.upcast(),
        Bound {
            item,
            body,
            meta,
            date_inline,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_filters_and_the_same_chip_shows_all_again() {
        crate::gtk_test::with_gtk(use_the_folder_row);
    }

    fn use_the_folder_row() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        for folder in ["Home", "Work"] {
            std::fs::create_dir_all(vault.join(folder)).unwrap();
        }
        let ctx = Ctx::for_tests(&vault, &dir.path().join("recents.json"));
        let view = LibraryView::new(
            Rc::new(RefCell::new(ctx)),
            Hooks {
                open: std::boxed::Box::new(|_| {}),
                trashed: std::boxed::Box::new(|_| {}),
                moved: std::boxed::Box::new(|_| {}),
            },
        );
        view.refresh();
        let chip = |at| view.chip_at(at).unwrap();
        chip(2).emit_clicked();
        assert!(view.naming.borrow().is_some(), "New folder asks for a name");
        assert!(view.chip_at(2).is_none(), "its chip is a field now");
        view.cancel_naming(false);
        chip(1).emit_clicked();
        assert_eq!(*view.location.borrow(), Location::Folder("Work".into()));
        // The row stays, with that folder marked; the same chip clears it.
        assert!(chip(1).has_css_class(CHIP_ON));
        assert!(!chip(0).has_css_class(CHIP_ON));
        chip(1).emit_clicked();
        assert_eq!(*view.location.borrow(), Location::Top);
        assert!(!chip(1).has_css_class(CHIP_ON));
    }

    #[test]
    fn the_tile_under_the_keyboard_is_not_a_selection_to_export() {
        crate::gtk_test::with_gtk(|| {
            let dir = tempfile::tempdir().unwrap();
            let vault = dir.path().join("vault");
            std::fs::create_dir_all(&vault).unwrap();
            for name in ["a.md", "b.md"] {
                std::fs::write(vault.join(name), "# T\n").unwrap();
            }
            let ctx = Ctx::for_tests(&vault, &dir.path().join("recents.json"));
            let hooks = Hooks {
                open: std::boxed::Box::new(|_| {}),
                trashed: std::boxed::Box::new(|_| {}),
                moved: std::boxed::Box::new(|_| {}),
            };
            let view = LibraryView::new(Rc::new(RefCell::new(ctx)), hooks);
            view.refresh();
            assert_eq!(view.selection_for_export(), None);
            view.select_paths(&[vault.join("a.md")]);
            assert_eq!(view.selection_for_export(), None);
            view.select_paths(&[vault.join("a.md"), vault.join("b.md")]);
            assert_eq!(view.selection_for_export().unwrap().len(), 2);
        });
    }
}
