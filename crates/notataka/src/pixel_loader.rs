use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::DrawingArea;

use crate::save_status::{loader_cells, LOADER_BOX, LOADER_CELL, LOADER_STEP_MS};

/// A monochrome, stepped pixel loader the size of a symbolic icon. It draws
/// in the widget's CSS colour, so it follows the theme.
#[derive(Clone)]
pub struct PixelLoader {
    pub area: DrawingArea,
    frame: Rc<Cell<usize>>,
    tick: Rc<RefCell<Option<glib::SourceId>>>,
}

impl PixelLoader {
    pub fn new() -> Self {
        let area = DrawingArea::builder()
            .content_width(LOADER_BOX)
            .content_height(LOADER_BOX)
            .css_classes(["notataka-loader"])
            .build();
        let frame = Rc::new(Cell::new(0usize));
        area.set_draw_func({
            let frame = frame.clone();
            move |area, cr, width, height| {
                let color = area.color();
                let x0 = f64::from((width - LOADER_BOX) / 2);
                let y0 = f64::from((height - LOADER_BOX) / 2);
                for (x, y, alpha) in loader_cells(frame.get()) {
                    cr.set_source_rgba(
                        f64::from(color.red()),
                        f64::from(color.green()),
                        f64::from(color.blue()),
                        f64::from(color.alpha()) * alpha,
                    );
                    cr.rectangle(
                        x0 + f64::from(x),
                        y0 + f64::from(y),
                        f64::from(LOADER_CELL),
                        f64::from(LOADER_CELL),
                    );
                    let _ = cr.fill();
                }
            }
        });
        Self {
            area,
            frame,
            tick: Rc::new(RefCell::new(None)),
        }
    }

    pub fn start(&self) {
        if self.tick.borrow().is_some() {
            return;
        }
        self.frame.set(0);
        self.area.queue_draw();
        let frame = self.frame.clone();
        // Weak, so a ticking loader never keeps a closed editor alive.
        let area = self.area.downgrade();
        let id = glib::timeout_add_local(Duration::from_millis(LOADER_STEP_MS), move || {
            let Some(area) = area.upgrade() else {
                return glib::ControlFlow::Break;
            };
            frame.set(frame.get().wrapping_add(1));
            area.queue_draw();
            glib::ControlFlow::Continue
        });
        *self.tick.borrow_mut() = Some(id);
    }

    pub fn stop(&self) {
        if let Some(id) = self.tick.borrow_mut().take() {
            id.remove();
        }
    }
}
