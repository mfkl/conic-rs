//! Conic's icons: the "VLC Redesign" set by Juxtopposed, as Conic draws
//! it. Each icon is a few layers of SVG path data on a 24 x 24 grid, filled
//! and/or stroked in one color; every shell draws them with its own 2D API
//! (Direct2D, Cairo, Core Graphics) from [`Layer::commands`].
//!
//! The set comes from Conic (`PlayerIcons.g.cs`); `set.rs` is generated
//! from it.

mod set;

pub use set::*;

/// The artwork's width and height.
pub const SIZE: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Round,
    Flat,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Round,
    Miter,
    Bevel,
}

/// One path of an icon, filled and/or stroked in the icon's color. Round
/// caps and joins unless the design says otherwise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub data: &'static str,
    pub fill: bool,
    /// The stroke's width on the 24 x 24 grid; 0 for none.
    pub stroke: f32,
    pub cap: Cap,
    pub join: Join,
    pub even_odd: bool,
}

impl Layer {
    pub const fn fill(data: &'static str) -> Self {
        Layer {
            data,
            fill: true,
            stroke: 0.0,
            cap: Cap::Round,
            join: Join::Round,
            even_odd: false,
        }
    }

    pub const fn stroke(data: &'static str, width: f32) -> Self {
        Layer {
            fill: false,
            stroke: width,
            ..Layer::fill(data)
        }
    }

    pub const fn stroked(self, width: f32) -> Self {
        Layer {
            stroke: width,
            ..self
        }
    }

    pub const fn cap(self, cap: Cap) -> Self {
        Layer { cap, ..self }
    }

    pub const fn join(self, join: Join) -> Self {
        Layer { join, ..self }
    }

    pub const fn even_odd(self) -> Self {
        Layer {
            even_odd: true,
            ..self
        }
    }

    /// The path as absolute commands. The set's data is checked by the
    /// tests, so this does not fail for it.
    pub fn commands(&self) -> Vec<Command> {
        parse(self.data).unwrap_or_default()
    }

    pub fn curves(&self) -> Vec<Command> {
        without_arcs(&self.commands())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Icon {
    pub name: &'static str,
    pub layers: &'static [Layer],
}

/// A point on the 24 x 24 grid.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// An absolute path command. Each ends at `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// Starts a figure.
    MoveTo {
        to: Point,
    },
    LineTo {
        to: Point,
    },
    CubicTo {
        c1: Point,
        c2: Point,
        to: Point,
    },
    /// An SVG elliptical arc; `rotation` in degrees.
    ArcTo {
        radius: Point,
        rotation: f32,
        large_arc: bool,
        sweep: bool,
        to: Point,
    },
    /// Closes the figure, back to its start.
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub at: usize,
    pub what: &'static str,
}

/// Parse the SVG path data the icons use: M, L, H, V, C, A and Z, absolute
/// or relative.
pub fn parse(data: &str) -> Result<Vec<Command>, ParseError> {
    let mut reader = Reader {
        text: data.as_bytes(),
        at: 0,
    };
    let mut commands = Vec::new();
    let mut command = b'M';
    let (mut x, mut y, mut start) = (0.0f32, 0.0f32, Point::default());
    while reader.skip_separators() {
        let c = reader.peek();
        if c.is_ascii_alphabetic() {
            command = c;
            reader.at += 1;
        } else if command.eq_ignore_ascii_case(&b'Z') {
            return Err(reader.error("numbers after Z"));
        }
        let relative = command.is_ascii_lowercase();
        let (ox, oy) = if relative { (x, y) } else { (0.0, 0.0) };
        match command.to_ascii_uppercase() {
            b'M' => {
                x = ox + reader.number()?;
                y = oy + reader.number()?;
                start = Point { x, y };
                commands.push(Command::MoveTo { to: start });
                // Pairs after a move are lines.
                command = if relative { b'l' } else { b'L' };
            }
            b'L' => {
                x = ox + reader.number()?;
                y = oy + reader.number()?;
                commands.push(Command::LineTo { to: Point { x, y } });
            }
            b'H' => {
                x = ox + reader.number()?;
                commands.push(Command::LineTo { to: Point { x, y } });
            }
            b'V' => {
                y = oy + reader.number()?;
                commands.push(Command::LineTo { to: Point { x, y } });
            }
            b'C' => {
                let c1 = Point {
                    x: ox + reader.number()?,
                    y: oy + reader.number()?,
                };
                let c2 = Point {
                    x: ox + reader.number()?,
                    y: oy + reader.number()?,
                };
                x = ox + reader.number()?;
                y = oy + reader.number()?;
                commands.push(Command::CubicTo {
                    c1,
                    c2,
                    to: Point { x, y },
                });
            }
            b'A' => {
                let radius = Point {
                    x: reader.number()?,
                    y: reader.number()?,
                };
                let rotation = reader.number()?;
                let large_arc = reader.flag()?;
                let sweep = reader.flag()?;
                x = ox + reader.number()?;
                y = oy + reader.number()?;
                commands.push(Command::ArcTo {
                    radius,
                    rotation,
                    large_arc,
                    sweep,
                    to: Point { x, y },
                });
            }
            b'Z' => {
                commands.push(Command::Close);
                (x, y) = (start.x, start.y);
            }
            _ => return Err(reader.error("unsupported command")),
        }
    }
    Ok(commands)
}

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> u8 {
        self.text[self.at]
    }

    fn error(&self, what: &'static str) -> ParseError {
        ParseError { at: self.at, what }
    }

    /// Skips spaces and commas; false at the end.
    fn skip_separators(&mut self) -> bool {
        while self.at < self.text.len()
            && (self.text[self.at].is_ascii_whitespace() || self.text[self.at] == b',')
        {
            self.at += 1;
        }
        self.at < self.text.len()
    }

    fn flag(&mut self) -> Result<bool, ParseError> {
        if !self.skip_separators() {
            return Err(self.error("arc flag expected"));
        }
        let flag = match self.peek() {
            b'0' => false,
            b'1' => true,
            _ => return Err(self.error("arc flag expected")),
        };
        self.at += 1;
        Ok(flag)
    }

    fn number(&mut self) -> Result<f32, ParseError> {
        if !self.skip_separators() {
            return Err(self.error("number expected"));
        }
        let start = self.at;
        if matches!(self.peek(), b'+' | b'-') {
            self.at += 1;
        }
        let (mut dot, mut exponent) = (false, false);
        while self.at < self.text.len() {
            match self.text[self.at] {
                b'0'..=b'9' => {}
                // "1.5.5" is 1.5 then .5.
                b'.' if !dot && !exponent => dot = true,
                b'e' | b'E' if !exponent => {
                    exponent = true;
                    if matches!(self.text.get(self.at + 1), Some(b'+' | b'-')) {
                        self.at += 1;
                    }
                }
                _ => break,
            }
            self.at += 1;
        }
        std::str::from_utf8(&self.text[start..self.at])
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or(ParseError {
                at: start,
                what: "number expected",
            })
    }
}

/// `commands` with each [`Command::ArcTo`] replaced by cubic curves, one per
/// quarter turn at most, after the SVG spec's endpoint-to-center conversion
/// (SVG 1.1, appendix F.6). A zero radius makes a line, as in SVG.
pub fn without_arcs(commands: &[Command]) -> Vec<Command> {
    let mut out = Vec::with_capacity(commands.len());
    let (mut at, mut start) = (Point::default(), Point::default());
    for &c in commands {
        match c {
            Command::MoveTo { to } => {
                (at, start) = (to, to);
                out.push(c);
            }
            Command::LineTo { to } | Command::CubicTo { to, .. } => {
                at = to;
                out.push(c);
            }
            Command::ArcTo {
                radius,
                rotation,
                large_arc,
                sweep,
                to,
            } => {
                arc_to_cubics(at, radius, rotation, large_arc, sweep, to, &mut out);
                at = to;
            }
            Command::Close => {
                at = start;
                out.push(c);
            }
        }
    }
    out
}

fn arc_to_cubics(
    from: Point,
    radius: Point,
    rotation: f32,
    large_arc: bool,
    sweep: bool,
    to: Point,
    out: &mut Vec<Command>,
) {
    use std::f64::consts::{FRAC_PI_2, TAU};

    if from == to {
        return;
    }
    let (mut rx, mut ry) = (f64::from(radius.x).abs(), f64::from(radius.y).abs());
    if rx == 0.0 || ry == 0.0 {
        out.push(Command::LineTo { to });
        return;
    }
    let (x1, y1, x2, y2) = (
        f64::from(from.x),
        f64::from(from.y),
        f64::from(to.x),
        f64::from(to.y),
    );
    let (sin, cos) = f64::from(rotation).to_radians().sin_cos();
    let (dx, dy) = ((x1 - x2) / 2.0, (y1 - y2) / 2.0);
    let (x1p, y1p) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let scale = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if scale > 1.0 {
        rx *= scale.sqrt();
        ry *= scale.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut k = (num / den).max(0.0).sqrt();
    if large_arc == sweep {
        k = -k;
    }
    let (cxp, cyp) = (k * rx * y1p / ry, -k * ry * x1p / rx);
    let (cx, cy) = (
        cos * cxp - sin * cyp + (x1 + x2) / 2.0,
        sin * cxp + cos * cyp + (y1 + y2) / 2.0,
    );
    let angle = |ux: f64, uy: f64| uy.atan2(ux);
    let start = angle((x1p - cxp) / rx, (y1p - cyp) / ry);
    let end = angle((-x1p - cxp) / rx, (-y1p - cyp) / ry);
    let mut delta = end - start;
    if sweep && delta < 0.0 {
        delta += TAU;
    } else if !sweep && delta > 0.0 {
        delta -= TAU;
    }
    if delta.abs() < 1e-9 {
        return;
    }

    // Each piece spans at most a quarter turn: a cubic with control arms of
    // 4/3 tan(θ/4) stays within 0.03% of the circle there.
    let pieces = (delta.abs() / FRAC_PI_2).ceil().max(1.0) as usize;
    let step = delta / pieces as f64;
    let arm = 4.0 / 3.0 * (step / 4.0).tan();
    let point = |t: f64| {
        let (s, c) = t.sin_cos();
        (rx * c, ry * s)
    };
    let derivative = |t: f64| {
        let (s, c) = t.sin_cos();
        (-rx * s, ry * c)
    };
    let place = |(x, y): (f64, f64)| Point {
        x: (cos * x - sin * y + cx) as f32,
        y: (sin * x + cos * y + cy) as f32,
    };
    let mut t = start;
    for i in 0..pieces {
        let t2 = t + step;
        let (p1, d1) = (point(t), derivative(t));
        let (p2, d2) = (point(t2), derivative(t2));
        let c1 = place((p1.0 + arm * d1.0, p1.1 + arm * d1.1));
        let c2 = place((p2.0 - arm * d2.0, p2.1 - arm * d2.1));
        let end = if i + 1 == pieces { to } else { place(p2) };
        out.push(Command::CubicTo { c1, c2, to: end });
        t = t2;
    }
}
