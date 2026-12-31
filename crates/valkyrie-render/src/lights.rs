//! The sun and the lamps, and the grid that says which lamps can reach a place. These need no
//! card.

use crate::shader_struct;
use valkyrie_core::Vec3;

/// The sun: far away, so it shines from one direction everywhere.
///
/// ```
/// let noon = valkyrie_render::Sun { towards: [0.0, 1.0, 0.0], ..Default::default() };
/// assert!(noon.colour[0] > 0.0);
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sun {
    /// The direction towards it; its length does not count.
    pub towards: [f32; 3],
    /// How bright a white surface facing it looks: linear red, green and blue, 1 for white.
    pub colour: [f32; 3],
    /// Half the angle it covers in the sky, in radians: wider makes softer shadows.
    pub softness: f32,
}

impl Default for Sun {
    fn default() -> Sun {
        Sun { towards: [0.42, 0.82, 0.39], colour: [0.85, 0.82, 0.76], softness: 0.012 }
    }
}

/// How the picture is taken: what an eye or a lens does to the light.
///
/// ```
/// let lens = valkyrie_render::Lens::default();
/// assert_eq!((lens.exposure, lens.motion_blur), (None, 0.0));
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Lens {
    /// What the light is multiplied by. `None`: it follows how bright the place is, between 0.45
    /// and 4.
    pub exposure: Option<f32>,
    /// How much of a frame's movement a moving thing smears over, 0 (off) to 1.
    pub motion_blur: f32,
    /// How much of the light spreads into a glow around it, 0 (off) to 1.
    pub bloom: f32,
}

impl Default for Lens {
    fn default() -> Lens {
        Lens { exposure: None, motion_blur: 0.0, bloom: 0.04 }
    }
}

/// What the sky is like, beside where the sun stands.
///
/// ```
/// let overcast = valkyrie_render::Sky { clouds: 0.9, ..Default::default() };
/// assert_eq!(overcast.night, 0.0);
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sky {
    /// 0 by day to 1 in the dead of night: stars and a moon come out, and the air is dark.
    pub night: f32,
    /// How much of the sky clouds cover, 0 to 1.
    pub clouds: f32,
    /// How thick the air is near the ground: the share of light lost in each m at height 0.
    /// 0.0002 is a clear day by the sea.
    pub fog: f32,
    /// Seconds since the start, which clouds and waves move by.
    pub seconds: f32,
}

impl Default for Sky {
    fn default() -> Sky {
        Sky { night: 0.0, clouds: 0.3, fog: 0.0002, seconds: 0.0 }
    }
}

/// How high the sun stands at noon, as a share of straight up, and the hours of dawn and dusk.
const DAWN: f32 = 6.0;
const DUSK: f32 = 18.0;

fn between(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The sun and how far into night it is at an hour of the day, 0 to 24: it rises in the east at
/// 6, stands in the south at noon and sets in the west at 18. In the night the moon takes its
/// place, much dimmer. Nothing jumps as the hour moves on.
///
/// ```
/// let (noon, night) = valkyrie_render::daylight(12.0);
/// assert!(noon.towards[1] > 0.8 && night == 0.0);
/// let (moon, night) = valkyrie_render::daylight(0.0);
/// assert!(moon.colour[0] < noon.colour[0] * 0.1 && night == 1.0);
/// ```
pub fn daylight(hour: f32) -> (Sun, f32) {
    let hour = if hour.is_finite() { hour.rem_euclid(24.0) } else { 12.0 };
    // Half a turn from dawn to dusk, the other half through the night.
    let turn = (hour - DAWN) / (DUSK - DAWN) * std::f32::consts::PI;
    let (height, east) = (turn.sin(), turn.cos());
    let night = between(0.08, -0.16, height);
    // The sun fades out as it goes under, and only then does the moon take its place from the
    // other side: where one hands over to the other, neither shines.
    let sun_up = height > -0.1;
    let (towards, colour, softness) = if sun_up {
        let low = between(0.35, -0.02, height);
        let strength = between(-0.1, 0.12, height);
        let colour = [0.95, 0.90 - 0.42 * low, 0.82 - 0.62 * low].map(|c| c * strength);
        ([east, height.max(0.02), 0.45], colour, 0.012)
    } else {
        let strength = between(-0.1, -0.3, height);
        let colour = [0.045, 0.06, 0.11].map(|c| c * strength);
        ([-east, (-height).max(0.02), 0.45], colour, 0.02)
    };
    (Sun { towards, colour, softness }, night)
}

/// A small light: a street lamp that shines all round, or a torch that shines in a cone.
///
/// ```
/// let lamp = valkyrie_render::Lamp { position: [0.0, 4.0, 0.0], strength: 16.0, ..Default::default() };
/// assert!(lamp.reach > 0.0);
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Lamp {
    /// Where, in m.
    pub position: [f64; 3],
    /// Linear red, green and blue, each 0 to 1.
    pub colour: [f32; 3],
    /// How bright a white surface facing it 1 m away looks, as for [`Sun::colour`]; it falls with
    /// the square of the distance.
    pub strength: f32,
    /// Nothing farther than this is lit, in m. At most 100.
    pub reach: f32,
    /// Its radius in m: larger makes softer shadows.
    pub size: f32,
    /// Where its cone points; of any length. It matters only when `cone` is under 360.
    pub aim: [f32; 3],
    /// The width of its cone from edge to edge, in degrees, 1 to 360: 360 shines all round.
    pub cone: f32,
    /// How much of the cone's half width fades out towards the edge, 0 to 1.
    pub soft: f32,
}

impl Lamp {
    /// The two numbers the card shapes the cone with: the light towards a direction `d` of
    /// length 1 is `clamp(dot(d, aim) + bias, 0, 1)` squared.
    fn shaped(&self) -> ([f32; 3], f32) {
        if self.cone >= 360.0 {
            return ([0.0; 3], 1.0);
        }
        let half = self.cone.max(1.0).to_radians() * 0.5;
        let edge = half.cos();
        let full = (half * (1.0 - self.soft.clamp(0.0, 1.0))).cos();
        let scale = 1.0 / (full - edge).max(1e-4);
        let aim = Vec3::from_array(self.aim).normalize_or(Vec3::NEG_Z);
        ((aim * scale).to_array(), -edge * scale)
    }
}

impl Default for Lamp {
    fn default() -> Lamp {
        Lamp {
            position: [0.0; 3],
            colour: [1.0, 0.85, 0.6],
            strength: 10.0,
            reach: 15.0,
            size: 0.15,
            aim: [0.0, -1.0, 0.0],
            cone: 360.0,
            soft: 0.2,
        }
    }
}

shader_struct! {
    /// What the lighting passes are told beside the frame.
    pub(crate) struct Scene {
        sun_towards: [f32; 4], // w: the angle it covers
        sun_colour: [f32; 4],
        grid: [f32; 4],   // the grid's north west corner seen from the eye, its cell and its cells a side
        frame_index: u32,
        has_history: u32,
        seconds: f32,
        night: f32,
        clouds: f32,
        fog: f32,
        eye_world: [f32; 4], // the eye's place, wrapped to 4 km, so waves and fog stand still
        dome: u32,          // the sky as seen in each direction
        lamps: u32,
        cells: u32,
        cell_lamps: u32,
        air: u32, // the sums of the lit air, or `NO_AIR`
    }
}

shader_struct! {
    /// One lamp, as the card reads it: measured from the eye.
    pub(crate) struct LampRow {
        position: [f32; 3],
        size: f32,
        colour: [f32; 3],
        reach: f32,
        aim: [f32; 3],
        bias: f32,
    }
}

/// Cells along each side of the grid of lamps, which is centred on the eye.
pub(crate) const GRID: u32 = 64;
/// The side of a cell in m.
pub(crate) const CELL: f32 = 8.0;
/// The farthest a lamp may reach, in m.
pub(crate) const LAMP_REACH: f32 = 100.0;
/// The most lamps one cell lists; of more, the weakest where the cell is are left out.
pub(crate) const CELL_LAMPS: usize = 64;

/// The lamps of one frame and, for each cell of the grid, which of them reach into it.
pub(crate) struct LampGrid {
    pub lamps: Vec<LampRow>,
    /// For each cell, row by row from the north west: where its list starts and how long it is.
    pub cells: Vec<[u32; 2]>,
    pub list: Vec<u32>,
}

/// Sorts the lamps into the grid around `eye`. A lamp that cannot reach the grid is left out, so
/// that far lamps cost nothing.
pub(crate) fn grid(lamps: &[Lamp], eye: [f64; 3]) -> LampGrid {
    let half = GRID as f32 * CELL * 0.5;
    let mut rows = Vec::new();
    // For each cell, the lamps in it with how strong each is at its middle.
    let mut found: Vec<Vec<(f32, u32)>> = vec![Vec::new(); (GRID * GRID) as usize];
    for lamp in lamps {
        let from_eye = Vec3::from_array([0, 1, 2].map(|i| (lamp.position[i] - eye[i]) as f32));
        let reach = lamp.reach.min(LAMP_REACH);
        let lit = lamp.strength > 0.0 && reach > 0.0 && from_eye.is_finite();
        if !lit || from_eye.x.abs() > half + reach || from_eye.z.abs() > half + reach {
            continue;
        }
        let number = rows.len() as u32;
        let (aim, bias) = lamp.shaped();
        rows.push(LampRow {
            position: from_eye.to_array(),
            size: lamp.size.max(0.0),
            colour: lamp.colour.map(|c| c.max(0.0) * lamp.strength),
            reach,
            aim,
            bias,
        });
        let cell = |v: f32| (((v + half) / CELL).floor().max(0.0) as u32).min(GRID - 1);
        for z in cell(from_eye.z - reach)..=cell(from_eye.z + reach) {
            for x in cell(from_eye.x - reach)..=cell(from_eye.x + reach) {
                // The nearest point of the cell to the lamp, seen from above.
                let low = [x as f32 * CELL - half, z as f32 * CELL - half];
                let dx = from_eye.x - from_eye.x.clamp(low[0], low[0] + CELL);
                let dz = from_eye.z - from_eye.z.clamp(low[1], low[1] + CELL);
                let near = dx * dx + dz * dz;
                if near > reach * reach {
                    continue;
                }
                found[(z * GRID + x) as usize].push((lamp.strength / (near + 1.0), number));
            }
        }
    }
    let mut cells = Vec::with_capacity(found.len());
    let mut list = Vec::new();
    for mut lamps in found {
        if lamps.len() > CELL_LAMPS {
            lamps.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            lamps.truncate(CELL_LAMPS);
            lamps.sort_by_key(|l| l.1);
        }
        cells.push([list.len() as u32, lamps.len() as u32]);
        list.extend(lamps.iter().map(|l| l.1));
    }
    LampGrid { lamps: rows, cells, list }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp(x: f64, z: f64, reach: f32) -> Lamp {
        Lamp { position: [x, 3.0, z], reach, ..Lamp::default() }
    }

    /// The lamps listed where a place seen from the eye is.
    fn at(grid: &LampGrid, x: f32, z: f32) -> Vec<u32> {
        let half = GRID as f32 * CELL * 0.5;
        let cell = |v: f32| ((v + half) / CELL) as usize;
        let [first, count] = grid.cells[cell(z) * GRID as usize + cell(x)];
        grid.list[first as usize..][..count as usize].to_vec()
    }

    #[test]
    fn the_day_passes_without_a_jump() {
        let mut before = daylight(0.0);
        for step in 1..=2400 {
            let now = daylight(step as f32 * 0.01);
            for i in 0..3 {
                assert!((now.0.colour[i] - before.0.colour[i]).abs() < 0.02, "at {step}");
            }
            assert!((now.1 - before.1).abs() < 0.02, "at {step}");
            before = now;
        }
        assert!(daylight(9.0).0.towards[0] > 0.0 && daylight(15.0).0.towards[0] < 0.0);
        assert!(daylight(17.7).0.colour[2] < daylight(12.0).0.colour[2] * 0.5);
    }

    #[test]
    fn a_cell_lists_the_lamps_that_reach_into_it_and_no_other() {
        let lamps = [lamp(1.0, 1.0, 6.0), lamp(100.0, 0.0, 15.0), lamp(5000.0, 0.0, 100.0)];
        let made = grid(&lamps, [0.0; 3]);
        // The farthest one cannot reach the grid at all.
        assert_eq!(made.lamps.len(), 2);
        assert_eq!(at(&made, 2.0, 2.0), [0]);
        assert_eq!(at(&made, 92.0, 4.0), [1]);
        assert_eq!(at(&made, 50.0, 4.0), [0_u32; 0]);
        // Measured from the eye.
        let moved = grid(&lamps, [100.0, 0.0, 0.0]);
        assert_eq!(at(&moved, 1.0, 1.0), [1]);
        assert_eq!(moved.lamps[1].position, [0.0, 3.0, 0.0]);
    }

    #[test]
    fn a_crowded_cell_keeps_the_strongest() {
        let mut lamps: Vec<Lamp> = (0..CELL_LAMPS + 5).map(|_| lamp(1.0, 1.0, 6.0)).collect();
        lamps.push(Lamp { strength: 1000.0, ..lamp(2.0, 2.0, 6.0) });
        let listed = at(&grid(&lamps, [0.0; 3]), 2.0, 2.0);
        assert_eq!(listed.len(), CELL_LAMPS);
        assert!(listed.contains(&(lamps.len() as u32 - 1)), "{listed:?}");
    }
}
