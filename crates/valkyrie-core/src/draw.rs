//! Lines and words drawn into pictures to find out what is going on, and the marks a game leaves
//! on its surfaces. They are only for show: nothing here is part of the World's hash, and nothing
//! in a simulation may read them back.

use crate::abi::{Reader, Writer};
use crate::{Error, Result};

/// The outline of a decal that has no picture of its own.
///
/// ```
/// assert_eq!(valkyrie_core::DecalShape::default(), valkyrie_core::DecalShape::Round);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DecalShape {
    /// A disc with a soft rim: a bullet hole, a scorch mark, a stain.
    #[default]
    Round,
    /// A disc with a ragged rim, each a little its own: thrown paint, mud, blood.
    Splat,
    /// A square with a sharp rim: a painted patch, a floor marking.
    Square,
}

/// What to draw, at places of the World in metres.
///
/// ```
/// let up = valkyrie_core::Mark::Line { from: [0.0; 3], to: [0.0, 1.0, 0.0] };
/// assert_ne!(up, valkyrie_core::Mark::Sphere { centre: [0.0; 3], radius: 1.0 });
/// ```
#[derive(Clone, PartialEq, Debug)]
pub enum Mark {
    /// A straight line.
    Line {
        /// One end, in m.
        from: [f64; 3],
        /// The other, in m.
        to: [f64; 3],
    },
    /// The twelve edges of a box.
    Box {
        /// Its middle, in m.
        centre: [f64; 3],
        /// Half its size along its own axes, in m.
        half: [f32; 3],
        /// How it is turned: x, y, z and w of a unit quaternion.
        turn: [f32; 4],
    },
    /// Three circles around a ball.
    Sphere {
        /// Its middle, in m.
        centre: [f64; 3],
        /// Its radius, in m.
        radius: f32,
    },
    /// A flat dark strip lying on a surface, such as a skid mark. Unlike the others it is part
    /// of the picture: lit, shadowed and hidden by what is in front of it.
    Patch {
        /// The middle of one end, on the surface, in m.
        from: [f64; 3],
        /// The middle of the other, in m.
        to: [f64; 3],
        /// Which way the surface faces there, of any length above 0.
        normal: [f32; 3],
        /// How wide, in m: drawn between 0.01 and 5.
        width: f32,
        /// How much of the surface it hides, 0 to 1. Below 1 the surface shows through it, and it
        /// fades to nothing towards its two sides.
        cover: f32,
    },
    /// A mark laid onto whatever surface is there, such as a bullet hole or paint. Unlike a
    /// patch it follows the shape of what it lies on. It is part of the picture: lit and hidden
    /// as the surface is. It stays where it was put, also when what was under it moves away.
    Decal {
        /// Its middle, on the surface, in m.
        at: [f64; 3],
        /// Which way the surface faces there, of any length above 0. Surfaces that face more
        /// than about 70 degrees away from this are left alone.
        normal: [f32; 3],
        /// Across, in m: drawn between 0.01 and 20. It reaches a quarter of this, at least
        /// 0.05 m, to each side of the surface.
        size: f32,
        /// How it is turned about `normal`, in radians.
        turn: f32,
        /// Its outline.
        shape: DecalShape,
        /// How much of the surface's colour it hides, 0 to 1.
        cover: f32,
    },
    /// Words facing the eye, ten pixels high.
    Text {
        /// Where its lower left corner is, in m.
        at: [f64; 3],
        /// One line, of which the first 80 letters are drawn.
        text: String,
    },
}

/// A mark with its colour and how long it stays.
///
/// ```
/// let mark = valkyrie_core::Mark::Sphere { centre: [0.0; 3], radius: 1.0 };
/// let drawing = valkyrie_core::Drawing { mark, colour: [1.0, 0.0, 0.0], ticks: 60 };
/// assert_eq!(drawing.ticks, 60);
/// ```
#[derive(Clone, PartialEq, Debug)]
pub struct Drawing {
    /// What.
    pub mark: Mark,
    /// Red, green and blue as seen, each 0 to 1.
    pub colour: [f32; 3],
    /// For how many ticks it is seen, counting the one it was drawn in; 0 is taken as 1.
    pub ticks: u32,
}

impl Drawing {
    /// Whether every number of it is one: a drawing with a number that is not is left out.
    pub fn finite(&self) -> bool {
        let points = |p: &[f64; 3]| p.iter().all(|v| v.is_finite());
        let numbers = |n: &[f32]| n.iter().all(|v| v.is_finite());
        numbers(&self.colour)
            && match &self.mark {
                Mark::Line { from, to } => points(from) && points(to),
                Mark::Box { centre, half, turn } => points(centre) && numbers(half) && numbers(turn),
                Mark::Sphere { centre, radius } => points(centre) && radius.is_finite(),
                Mark::Text { at, .. } => points(at),
                Mark::Patch { from, to, normal, width, cover } => {
                    points(from) && points(to) && numbers(normal) && width.is_finite() && cover.is_finite()
                }
                Mark::Decal { at, normal, size, turn, cover, .. } => {
                    points(at) && numbers(normal) && numbers(&[*size, *turn, *cover])
                }
            }
    }

    /// Writes it as it crosses from game code to the engine.
    pub fn encode(&self, into: &mut Writer) {
        let points = |w: &mut Writer, at: &[f64; 3]| at.iter().for_each(|&v| w.f64(v));
        match &self.mark {
            Mark::Line { from, to } => {
                into.u8(0);
                points(into, from);
                points(into, to);
            }
            Mark::Box { centre, half, turn } => {
                into.u8(1);
                points(into, centre);
                half.iter().chain(turn).for_each(|&v| into.f32(v));
            }
            Mark::Sphere { centre, radius } => {
                into.u8(2);
                points(into, centre);
                into.f32(*radius);
            }
            Mark::Text { at, text } => {
                into.u8(3);
                points(into, at);
                into.str(text);
            }
            Mark::Patch { from, to, normal, width, cover } => {
                into.u8(4);
                points(into, from);
                points(into, to);
                normal.iter().for_each(|&v| into.f32(v));
                into.f32(*width);
                into.f32(*cover);
            }
            Mark::Decal { at, normal, size, turn, shape, cover } => {
                into.u8(5);
                points(into, at);
                normal.iter().for_each(|&v| into.f32(v));
                into.f32(*size);
                into.f32(*turn);
                into.u8(*shape as u8);
                into.f32(*cover);
            }
        }
        self.colour.iter().for_each(|&v| into.f32(v));
        into.u32(self.ticks);
    }

    /// Reads what [`encode`](Drawing::encode) wrote.
    pub fn decode(from: &mut Reader<'_>) -> Result<Drawing> {
        fn point(r: &mut Reader<'_>) -> Result<[f64; 3]> {
            Ok([r.f64()?, r.f64()?, r.f64()?])
        }
        fn three(r: &mut Reader<'_>) -> Result<[f32; 3]> {
            Ok([r.f32()?, r.f32()?, r.f32()?])
        }
        fn unknown(message: String) -> Error {
            Error::new("script.bad_bytes", message, "build the module with this engine's `valkyrie-game`")
        }
        let mark = match from.u8()? {
            0 => Mark::Line { from: point(from)?, to: point(from)? },
            1 => {
                let (centre, half) = (point(from)?, three(from)?);
                Mark::Box { centre, half, turn: [from.f32()?, from.f32()?, from.f32()?, from.f32()?] }
            }
            2 => Mark::Sphere { centre: point(from)?, radius: from.f32()? },
            3 => Mark::Text { at: point(from)?, text: from.str()? },
            4 => {
                let (start, to) = (point(from)?, point(from)?);
                Mark::Patch { from: start, to, normal: three(from)?, width: from.f32()?, cover: from.f32()? }
            }
            5 => {
                let (at, normal, size, turn) = (point(from)?, three(from)?, from.f32()?, from.f32()?);
                let shape = match from.u8()? {
                    0 => DecalShape::Round,
                    1 => DecalShape::Splat,
                    2 => DecalShape::Square,
                    other => return Err(unknown(format!("game code drew a decal of shape {other}"))),
                };
                Mark::Decal { at, normal, size, turn, shape, cover: from.f32()? }
            }
            other => return Err(unknown(format!("game code drew a mark of kind {other}"))),
        };
        Ok(Drawing { mark, colour: three(from)?, ticks: from.u32()? })
    }
}
