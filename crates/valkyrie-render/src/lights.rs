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

/// A small light that shines all round, such as a street lamp.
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
}

impl Default for Lamp {
    fn default() -> Lamp {
        Lamp { position: [0.0; 3], colour: [1.0, 0.85, 0.6], strength: 10.0, reach: 15.0, size: 0.15 }
    }
}

shader_struct! {
    /// What the lighting passes are told beside the frame.
    pub(crate) struct Scene {
        sun_towards: [f32; 4], // w: the angle it covers
        sun_colour: [f32; 4],
        sky: [f32; 4],    // what is seen where there is nothing
        around: [f32; 4], // light from all round
        grid: [f32; 4],   // the grid's north west corner seen from the eye, its cell and its cells a side
        frame_index: u32,
        has_history: u32,
        scene: u32,
        lamps: u32,
        cells: u32,
        cell_lamps: u32,
    }
}

shader_struct! {
    /// One lamp, as the card reads it: measured from the eye.
    pub(crate) struct LampRow {
        position: [f32; 3],
        size: f32,
        colour: [f32; 3],
        reach: f32,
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
        rows.push(LampRow {
            position: from_eye.to_array(),
            size: lamp.size.max(0.0),
            colour: lamp.colour.map(|c| c.max(0.0) * lamp.strength),
            reach,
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
