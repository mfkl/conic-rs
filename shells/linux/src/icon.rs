//! Conic's icons (`core/icons`) drawn with cairo: a small drawing area that
//! shows one icon, scaled from the 24 x 24 grid, in the widget's CSS color
//! (so a button's hover, disabled and OSD styles apply to it).

use std::cell::Cell;
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::rc::Rc;

use gtk::cairo;
use gtk::prelude::*;
use icons::{Cap, Command, Icon, Join, Layer, Point};

/// An icon in a drawing area of `size` pixels; `set` swaps the icon.
#[derive(Clone)]
pub struct IconView {
    area: gtk::DrawingArea,
    icon: Rc<Cell<&'static Icon>>,
}

impl IconView {
    pub fn new(icon: &'static Icon, size: i32) -> Self {
        let area = gtk::DrawingArea::builder()
            .content_width(size)
            .content_height(size)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .can_target(false)
            .build();
        // The button carries the name; the drawing is decoration.
        area.set_accessible_role(gtk::AccessibleRole::Presentation);
        let shown = Rc::new(Cell::new(icon));
        let current = shown.clone();
        area.set_draw_func(move |area, cr, width, height| {
            let c = area.color();
            cr.set_source_rgba(
                c.red().into(),
                c.green().into(),
                c.blue().into(),
                c.alpha().into(),
            );
            draw(cr, current.get(), width, height);
        });
        IconView { area, icon: shown }
    }

    pub fn widget(&self) -> &gtk::DrawingArea {
        &self.area
    }

    pub fn set(&self, icon: &'static Icon) {
        if !std::ptr::eq(self.icon.get(), icon) {
            self.icon.set(icon);
            self.area.queue_draw();
        }
    }
}

/// A button showing `icon`, flat and round as in the bars.
pub fn button(icon: &'static Icon, size: i32) -> (gtk::Button, IconView) {
    let view = IconView::new(icon, size);
    let b = gtk::Button::new();
    b.set_child(Some(view.widget()));
    b.add_css_class("flat");
    b.add_css_class("circular");
    (b, view)
}

/// Draw `icon` centered in `width` x `height`, in the current source.
fn draw(cr: &cairo::Context, icon: &Icon, width: i32, height: i32) {
    let side = width.min(height) as f64;
    let scale = side / icons::SIZE as f64;
    let _ = cr.save();
    cr.translate((width as f64 - side) / 2.0, (height as f64 - side) / 2.0);
    cr.scale(scale, scale);
    for layer in icon.layers {
        cr.new_path();
        path(cr, layer);
        cr.set_fill_rule(if layer.even_odd {
            cairo::FillRule::EvenOdd
        } else {
            cairo::FillRule::Winding
        });
        if layer.fill {
            let _ = cr.fill_preserve();
        }
        if layer.stroke > 0.0 {
            cr.set_line_width(layer.stroke as f64);
            cr.set_line_cap(match layer.cap {
                Cap::Round => cairo::LineCap::Round,
                Cap::Flat => cairo::LineCap::Butt,
                Cap::Square => cairo::LineCap::Square,
            });
            cr.set_line_join(match layer.join {
                Join::Round => cairo::LineJoin::Round,
                Join::Miter => cairo::LineJoin::Miter,
                Join::Bevel => cairo::LineJoin::Bevel,
            });
            let _ = cr.stroke_preserve();
        }
    }
    cr.new_path();
    let _ = cr.restore();
}

thread_local! {
    /// Parsed layers, by their path data.
    static PARSED: std::cell::RefCell<HashMap<usize, Rc<[Command]>>> = Default::default();
}

fn commands(layer: &Layer) -> Rc<[Command]> {
    PARSED.with(|p| {
        p.borrow_mut()
            .entry(layer.data.as_ptr() as usize)
            .or_insert_with(|| layer.commands().into())
            .clone()
    })
}

fn path(cr: &cairo::Context, layer: &Layer) {
    let mut at = Point::default();
    for command in commands(layer).iter() {
        match *command {
            Command::MoveTo { to } => cr.move_to(to.x.into(), to.y.into()),
            Command::LineTo { to } => cr.line_to(to.x.into(), to.y.into()),
            Command::CubicTo { c1, c2, to } => cr.curve_to(
                c1.x.into(),
                c1.y.into(),
                c2.x.into(),
                c2.y.into(),
                to.x.into(),
                to.y.into(),
            ),
            Command::ArcTo {
                radius,
                rotation,
                large_arc,
                sweep,
                to,
            } => arc(cr, at, radius, rotation, large_arc, sweep, to),
            Command::Close => cr.close_path(),
        }
        at = match *command {
            Command::MoveTo { to }
            | Command::LineTo { to }
            | Command::CubicTo { to, .. }
            | Command::ArcTo { to, .. } => to,
            Command::Close => cr
                .current_point()
                .map(|(x, y)| Point {
                    x: x as f32,
                    y: y as f32,
                })
                .unwrap_or(at),
        };
    }
}

/// An SVG elliptical arc from `from` to `to`, in cairo's center form (SVG 1.1,
/// appendix F.6.5 and F.6.6).
fn arc(
    cr: &cairo::Context,
    from: Point,
    radius: Point,
    rotation: f32,
    large_arc: bool,
    sweep: bool,
    to: Point,
) {
    let (x1, y1, x2, y2) = (from.x as f64, from.y as f64, to.x as f64, to.y as f64);
    let (mut rx, mut ry) = ((radius.x as f64).abs(), (radius.y as f64).abs());
    if rx == 0.0 || ry == 0.0 {
        cr.line_to(x2, y2);
        return;
    }
    if x1 == x2 && y1 == y2 {
        return;
    }
    let phi = (rotation as f64).to_radians();
    let (sin, cos) = phi.sin_cos();
    let (dx, dy) = ((x1 - x2) / 2.0, (y1 - y2) / 2.0);
    let x1p = cos * dx + sin * dy;
    let y1p = -sin * dx + cos * dy;
    // Radii too small to reach: scale them up.
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut k = (num / den).max(0.0).sqrt();
    if large_arc == sweep {
        k = -k;
    }
    let cxp = k * rx * y1p / ry;
    let cyp = -k * ry * x1p / rx;
    let cx = cos * cxp - sin * cyp + (x1 + x2) / 2.0;
    let cy = sin * cxp + cos * cyp + (y1 + y2) / 2.0;
    let angle = |ux: f64, uy: f64| uy.atan2(ux);
    let start = angle((x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut delta = angle((-x1p - cxp) / rx, (-y1p - cyp) / ry) - start;
    if sweep && delta < 0.0 {
        delta += TAU;
    } else if !sweep && delta > 0.0 {
        delta -= TAU;
    }
    // On the unit circle, then placed: rotated, scaled to the radii.
    let _ = cr.save();
    cr.translate(cx, cy);
    cr.rotate(phi);
    cr.scale(rx, ry);
    // SVG's sweep 1 is the positive angle direction, as cairo's arc().
    if delta >= 0.0 {
        cr.arc(0.0, 0.0, 1.0, start, start + delta);
    } else {
        cr.arc_negative(0.0, 0.0, 1.0, start, start + delta);
    }
    let _ = cr.restore();
}
