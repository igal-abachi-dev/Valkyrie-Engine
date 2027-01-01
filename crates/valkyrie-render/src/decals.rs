//! Pictures laid onto surfaces: bullet holes, tyre marks, paint. They are applied where the colour
//! of each pixel is worked out, so they are lit, shadowed and hidden as the surface is.

use crate::{TextureId, shader_struct};
use valkyrie_core::{DecalShape, Quat, Vec3};

/// A picture, or an outline filled with one colour, laid onto whatever surface lies inside its
/// box. It does not show on water, on unlit or see-through surfaces, or in mirrors.
///
/// ```
/// let hole = valkyrie_render::Decal { position: [1.0, 0.0, 2.0], ..Default::default() };
/// assert_eq!(hole.cover, 1.0);
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Decal {
    /// The middle of the box, on the surface, in m.
    pub position: [f64; 3],
    /// How the box is turned. Its own y points out of the surface it lies on, its x and z run
    /// along the picture. Surfaces that face more than about 70 degrees away from y are left alone.
    pub rotation: Quat,
    /// Across, through and along, in m: each drawn between 0.01 and 20.
    pub size: [f32; 3],
    /// Red, green and blue, each 0 to 1. It tints `map`, or fills `shape`.
    pub colour: [f32; 3],
    /// How much of the surface's colour it hides, 0 to 1.
    pub cover: f32,
    /// How rough the covered surface becomes, 0 a mirror to 1 chalk; none leaves it as it is.
    pub roughness: Option<f32>,
    /// The outline, when there is no `map`.
    pub shape: DecalShape,
    /// A colour texture instead of an outline; its fourth byte says where it covers.
    pub map: Option<TextureId>,
}

impl Default for Decal {
    fn default() -> Decal {
        Decal {
            position: [0.0; 3],
            rotation: Quat::IDENTITY,
            size: [0.2, 0.1, 0.2],
            colour: [0.02; 3],
            cover: 1.0,
            roughness: None,
            shape: DecalShape::Round,
            map: None,
        }
    }
}

shader_struct! {
    /// One decal, as the card reads it: measured from the eye.
    pub(crate) struct DecalRow {
        position: [f32; 3],
        cover: f32,
        across: [f32; 3], // the dot with it runs from -1 to 1 across the box
        shape: u32,
        rise: [f32; 3], // as `across`, through the box; it points out of the surface
        map: u32,      // the texture, or `u32::MAX`
        along: [f32; 3],
        seed: u32,
        colour: [f32; 3],
        roughness: f32, // below 0: the surface's own
    }
}

/// Cells along each side of the grid of decals, which is centred on the eye.
pub(crate) const GRID: u32 = 64;
/// The side of a cell in m. Decals past half the grid, 64 m, are not drawn.
pub(crate) const CELL: f32 = 2.0;
/// The most decals one cell lists; of more, the earliest are left out, so that the last laid lie
/// on top and stay.
pub(crate) const CELL_DECALS: usize = 16;

/// The decals of one frame and, for each cell of the grid, which of them reach into it.
pub(crate) struct DecalGrid {
    pub rows: Vec<DecalRow>,
    /// The picture of each row.
    pub maps: Vec<Option<TextureId>>,
    /// For each cell, row by row from the north west: where its list starts and how long it is.
    pub cells: Vec<[u32; 2]>,
    pub list: Vec<u32>,
}

/// Sorts the decals into the grid around `eye`, keeping their order. No decals make no cells.
pub(crate) fn grid(decals: &[Decal], eye: [f64; 3]) -> DecalGrid {
    let half = GRID as f32 * CELL * 0.5;
    let mut made = DecalGrid { rows: Vec::new(), maps: Vec::new(), cells: Vec::new(), list: Vec::new() };
    let mut found: Vec<Vec<u32>> = Vec::new();
    for decal in decals {
        let from_eye = Vec3::from_array([0, 1, 2].map(|i| (decal.position[i] - eye[i]) as f32));
        let halves =
            Vec3::from_array(decal.size.map(|s| if s.is_finite() { s.clamp(0.01, 20.0) / 2.0 } else { 0.005 }));
        let turn = decal.rotation.normalize();
        // How far the turned box reaches to each side of its middle, along the World's axes.
        let axes = [turn * Vec3::X * halves.x, turn * Vec3::Y * halves.y, turn * Vec3::Z * halves.z];
        let reach = axes[0].abs() + axes[1].abs() + axes[2].abs();
        let seen = decal.cover > 0.0 && from_eye.is_finite() && turn.is_finite();
        if !seen || from_eye.x.abs() > half + reach.x || from_eye.z.abs() > half + reach.z {
            continue;
        }
        let number = made.rows.len() as u32;
        // By its place in the World, so that a splat keeps its outline as the eye moves.
        let seed = decal
            .position
            .iter()
            .fold(0_u32, |seed, v| seed.rotate_left(11) ^ ((v * 64.0).round() as i64 as u32).wrapping_mul(0x9E37_79B9));
        made.rows.push(DecalRow {
            position: from_eye.to_array(),
            cover: decal.cover.min(1.0),
            across: (turn * Vec3::X / halves.x).to_array(),
            shape: decal.shape as u32,
            rise: (turn * Vec3::Y / halves.y).to_array(),
            map: u32::MAX,
            along: (turn * Vec3::Z / halves.z).to_array(),
            seed,
            colour: decal.colour.map(|c| c.clamp(0.0, 1.0)),
            roughness: decal.roughness.map_or(-1.0, |r| r.clamp(0.0, 1.0)),
        });
        made.maps.push(decal.map);
        if found.is_empty() {
            found = vec![Vec::new(); (GRID * GRID) as usize];
        }
        let cell = |v: f32| (((v + half) / CELL).floor().max(0.0) as u32).min(GRID - 1);
        for z in cell(from_eye.z - reach.z)..=cell(from_eye.z + reach.z) {
            for x in cell(from_eye.x - reach.x)..=cell(from_eye.x + reach.x) {
                found[(z * GRID + x) as usize].push(number);
            }
        }
    }
    for decals in found {
        let kept = &decals[decals.len().saturating_sub(CELL_DECALS)..];
        made.cells.push([made.list.len() as u32, kept.len() as u32]);
        made.list.extend_from_slice(kept);
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, z: f64) -> Decal {
        Decal { position: [x, 0.0, z], ..Decal::default() }
    }

    fn listed(grid: &DecalGrid, x: f32, z: f32) -> &[u32] {
        let cell = |v: f32| ((v + GRID as f32 * CELL * 0.5) / CELL) as usize;
        let [first, count] = grid.cells[cell(z) * GRID as usize + cell(x)];
        &grid.list[first as usize..][..count as usize]
    }

    #[test]
    fn a_cell_lists_the_decals_in_it_in_the_order_laid() {
        let made = grid(&[at(1.0, 1.0), at(900.0, 0.0), at(1.5, 1.0), at(9.0, 1.0)], [0.0; 3]);
        assert_eq!(made.rows.len(), 3);
        assert_eq!(listed(&made, 1.0, 1.0), [0, 1]);
        assert_eq!(listed(&made, 9.0, 1.0), [2]);
        assert!(grid(&[], [0.0; 3]).cells.is_empty());
    }

    #[test]
    fn a_crowded_cell_keeps_the_last_laid() {
        let decals = vec![at(1.0, 1.0); CELL_DECALS + 3];
        let made = grid(&decals, [0.0; 3]);
        assert_eq!(listed(&made, 1.0, 1.0)[0], 3);
        assert_eq!(listed(&made, 1.0, 1.0).len(), CELL_DECALS);
    }
}
