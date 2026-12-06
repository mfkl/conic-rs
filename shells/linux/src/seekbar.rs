//! The seek bar across the control bar: a track, the played part in VLC
//! orange, a knob. A drag previews (the shell shows the time under the
//! knob) and its release commits; a click is a drag that did not move.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;

const HEIGHT: i32 = 24;
const TRACK: f64 = 4.0;
const KNOB: f64 = 7.0;
/// VLC orange.
const ACCENT: (f64, f64, f64) = (1.0, 0.533, 0.0);

type Commit = Box<dyn Fn(f64)>;

#[derive(Default)]
struct Inner {
    position: Cell<f64>,
    drag: Cell<Option<f64>>,
    commit: RefCell<Option<Commit>>,
}

#[derive(Clone)]
pub struct SeekBar {
    area: gtk::DrawingArea,
    inner: Rc<Inner>,
}

impl SeekBar {
    pub fn new(name: &str) -> Self {
        let area = gtk::DrawingArea::builder()
            .accessible_role(gtk::AccessibleRole::Slider)
            .content_height(HEIGHT)
            .hexpand(true)
            .build();
        area.set_tooltip_text(Some(name));
        area.update_property(&[
            gtk::accessible::Property::Label(name),
            gtk::accessible::Property::ValueMin(0.0),
            gtk::accessible::Property::ValueMax(1.0),
        ]);
        area.set_cursor_from_name(Some("pointer"));
        let inner = Rc::new(Inner::default());

        let state = inner.clone();
        area.set_draw_func(move |area, cr, width, height| {
            let w = width as f64;
            let y = height as f64 / 2.0;
            let p = state
                .drag
                .get()
                .unwrap_or(state.position.get())
                .clamp(0.0, 1.0);
            let enabled = area.is_sensitive();
            let fg = area.color();
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            cr.set_line_width(TRACK);
            cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.3);
            cr.move_to(KNOB, y);
            cr.line_to(w - KNOB, y);
            let _ = cr.stroke();
            if !enabled {
                return;
            }
            let x = KNOB + p * (w - 2.0 * KNOB);
            cr.set_source_rgb(ACCENT.0, ACCENT.1, ACCENT.2);
            cr.move_to(KNOB, y);
            cr.line_to(x, y);
            let _ = cr.stroke();
            cr.arc(x, y, KNOB, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        });

        let drag = gtk::GestureDrag::new();
        let state = inner.clone();
        let at = move |area: &gtk::DrawingArea, x: f64| {
            let w = area.width() as f64 - 2.0 * KNOB;
            if w <= 0.0 {
                0.0
            } else {
                ((x - KNOB) / w).clamp(0.0, 1.0)
            }
        };
        let a = area.clone();
        drag.connect_drag_begin(move |_, x, _| {
            if a.is_sensitive() {
                state.drag.set(Some(at(&a, x)));
                a.queue_draw();
            }
        });
        let state = inner.clone();
        let a = area.clone();
        drag.connect_drag_update(move |g, dx, _| {
            if state.drag.get().is_some()
                && let Some((x, _)) = g.start_point()
            {
                state.drag.set(Some(at(&a, x + dx)));
                a.queue_draw();
            }
        });
        let state = inner.clone();
        let a = area.clone();
        drag.connect_drag_end(move |_, _, _| {
            if let Some(position) = state.drag.take() {
                state.position.set(position);
                if let Some(commit) = state.commit.borrow().as_ref() {
                    commit(position);
                }
                a.queue_draw();
            }
        });
        area.add_controller(drag);
        SeekBar { area, inner }
    }

    pub fn widget(&self) -> &gtk::DrawingArea {
        &self.area
    }

    /// The drag in progress, as a position in [0, 1].
    pub fn drag(&self) -> Option<f64> {
        self.inner.drag.get()
    }

    /// Called with the position in [0, 1] when a drag or click ends.
    pub fn connect_commit(&self, f: impl Fn(f64) + 'static) {
        *self.inner.commit.borrow_mut() = Some(Box::new(f));
    }

    /// Where the knob is, and the elapsed time as read out.
    pub fn set_position(&self, position: f64, text: &str) {
        self.inner.position.set(position);
        self.area.update_property(&[
            gtk::accessible::Property::ValueNow(position),
            gtk::accessible::Property::ValueText(text),
        ]);
        self.area.queue_draw();
    }

    pub fn set_sensitive(&self, sensitive: bool) {
        if !sensitive {
            self.inner.drag.set(None);
        }
        self.area.set_sensitive(sensitive);
    }
}
