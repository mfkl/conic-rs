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
