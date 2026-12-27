//! Lays out the folder chips: side by side at their own width, wrapping onto
//! more lines. GTK's `FlowBox` lines them up in columns and spreads them over
//! a wide window, which leaves uneven gaps.

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{Allocation, Orientation, SizeRequestMode, Widget};

pub const GAP: i32 = 8;
const LINE_GAP: i32 = 6;

/// Where chips of these `(width, height)`s go in `available` pixels, as
/// `(x, y, width, height)`, and the height of it all.
fn place(sizes: &[(i32, i32)], available: i32) -> (Vec<(i32, i32, i32, i32)>, i32) {
    let (mut x, mut y, mut line) = (0, 0, 0);
    let mut placed = Vec::with_capacity(sizes.len());
    for &(width, height) in sizes {
        let width = width.min(available);
        if x > 0 && x + width > available {
            x = 0;
            y += line + LINE_GAP;
            line = 0;
        }
        placed.push((x, y, width, height));
        x += width + GAP;
        line = line.max(height);
    }
    (placed, y + line)
}

fn children(widget: &Widget) -> Vec<Widget> {
    std::iter::successors(widget.first_child(), |w| w.next_sibling())
        .filter(|w| w.should_layout())
        .collect()
}

/// Each child's natural size, no wider than `available` where it can shrink.
fn sizes(children: &[Widget], available: i32) -> Vec<(i32, i32)> {
    children
        .iter()
        .map(|child| {
            let (min, natural, _, _) = child.measure(Orientation::Horizontal, -1);
            let width = natural.min(available).max(min);
            (width, child.measure(Orientation::Vertical, width).1)
        })
        .collect()
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct ChipLayout;

    #[glib::object_subclass]
    impl ObjectSubclass for ChipLayout {
        const NAME: &'static str = "NotatakaChipLayout";
        type Type = super::ChipLayout;
        type ParentType = gtk4::LayoutManager;
    }

    impl ObjectImpl for ChipLayout {}

    impl LayoutManagerImpl for ChipLayout {
        fn request_mode(&self, _widget: &Widget) -> SizeRequestMode {
            SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            widget: &Widget,
            orientation: Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let children = children(widget);
            if orientation == Orientation::Horizontal {
                let widths = children.iter().map(|c| c.measure(orientation, -1));
                let (min, natural) = widths.fold((0, 0), |(min, sum), (m, n, _, _)| {
                    (min.max(m), sum + n + GAP)
                });
                return (min, (natural - GAP).max(min), -1, -1);
            }
            let available = if for_size < 0 { i32::MAX / 2 } else { for_size };
            let (_, height) = place(&sizes(&children, available), available);
            (height, height, -1, -1)
        }

        fn allocate(&self, widget: &Widget, width: i32, _height: i32, _baseline: i32) {
            let children = children(widget);
            let (placed, _) = place(&sizes(&children, width), width);
            for (child, (x, y, w, h)) in children.iter().zip(placed) {
                child.size_allocate(&Allocation::new(x, y, w, h), -1);
            }
        }
    }
}

glib::wrapper! {
    pub struct ChipLayout(ObjectSubclass<imp::ChipLayout>)
        @extends gtk4::LayoutManager;
}

impl Default for ChipLayout {
    fn default() -> Self {
        glib::Object::new()
    }
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn a_wide_window_does_not_spread_the_chips() {
        let (placed, height) = place(&[(100, 28), (50, 28), (70, 28)], 2500);
        assert_eq!(
            placed,
            [(0, 0, 100, 28), (108, 0, 50, 28), (166, 0, 70, 28)]
        );
        assert_eq!(height, 28);
    }

    #[test]
    fn a_wrapped_line_keeps_its_own_gaps() {
        let (placed, height) = place(&[(100, 28), (50, 28), (40, 28), (60, 28)], 160);
        let at: Vec<_> = placed.iter().map(|p| (p.0, p.1)).collect();
        assert_eq!(at, [(0, 0), (108, 0), (0, 34), (48, 34)]);
        assert_eq!(height, 62);
    }

    #[test]
    fn an_empty_row_has_no_height() {
        assert_eq!(place(&[], 100).1, 0);
    }
}
