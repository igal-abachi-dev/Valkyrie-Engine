//! The few shapes that stand in for real models until the asset tools of milestone 7: a box, a
//! ball, an upright cylinder and a flat square, each 1 m across before it is scaled.

use crate::{MeshId, Meshes, Vertex};
use valkyrie_core::Result;

/// Which built-in shape.
///
/// ```
/// use valkyrie_render::Shape;
///
/// assert_eq!(Shape::default(), Shape::Box);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Shape {
    /// 1 m along each side, centred.
    #[default]
    Box,
    /// 1 m across.
    Ball,
    /// 1 m across and 1 m tall, upright.
    Cylinder,
    /// 1 m by 1 m, level and seen from above.
    Plane,
}

/// Where each shape's mesh is.
///
/// ```
/// use valkyrie_render::{Meshes, Shape, Shapes};
///
/// let mut meshes = Meshes::new();
/// let shapes = Shapes::add_to(&mut meshes)?;
/// assert_eq!(meshes.mesh(shapes.mesh(Shape::Plane)).cluster_count, 1);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Shapes([MeshId; 4]);

/// Steps around the ball and the cylinder.
const AROUND: u32 = 32;
/// Steps from the ball's bottom to its top.
const UPWARD: u32 = 16;

impl Shapes {
    /// Adds the four meshes, all facing outwards.
    ///
    /// ```
    /// use valkyrie_render::{Meshes, Shapes};
    ///
    /// let mut meshes = Meshes::new();
    /// Shapes::add_to(&mut meshes)?;
    /// assert!(meshes.triangles() > 1000);
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn add_to(meshes: &mut Meshes) -> Result<Shapes> {
        let mut add = |(vertices, indices): (Vec<Vertex>, Vec<u32>)| meshes.add(&vertices, &indices, false);
        Ok(Shapes([add(cube())?, add(ball())?, add(cylinder())?, add(plane())?]))
    }

    /// The mesh of a shape.
    ///
    /// ```no_run
    /// # fn pick(shapes: valkyrie_render::Shapes) {
    /// let mesh = shapes.mesh(valkyrie_render::Shape::Ball);
    /// # }
    /// ```
    pub fn mesh(&self, shape: Shape) -> MeshId {
        self.0[shape as usize]
    }
}

type Parts = (Vec<Vertex>, Vec<u32>);

/// Four corners, counter-clockwise seen from outside.
fn side((vertices, indices): &mut Parts, corners: [[f32; 3]; 4]) {
    let first = vertices.len() as u32;
    let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    vertices.extend(corners.iter().zip(uvs).map(|(&position, uv)| Vertex { position, uv }));
    indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
}

fn cube() -> Parts {
    let h = 0.5;
    let corner = |i: usize| {
        [[-h, -h, -h], [h, -h, -h], [h, h, -h], [-h, h, -h], [-h, -h, h], [h, -h, h], [h, h, h], [-h, h, h]][i]
    };
    let mut parts = Parts::default();
    for quad in [[4, 5, 6, 7], [1, 0, 3, 2], [5, 1, 2, 6], [0, 4, 7, 3], [7, 6, 2, 3], [0, 1, 5, 4]] {
        side(&mut parts, quad.map(corner));
    }
    parts
}

fn plane() -> Parts {
    let mut parts = Parts::default();
    side(&mut parts, [[-0.5, 0.0, 0.5], [0.5, 0.0, 0.5], [0.5, 0.0, -0.5], [-0.5, 0.0, -0.5]]);
    parts
}

/// A point of the circle of radius 0.5 around the upright axis, going round counter-clockwise
/// seen from above.
fn around(step: u32, radius: f32, height: f32) -> [f32; 3] {
    let angle = std::f32::consts::TAU * (step % AROUND) as f32 / AROUND as f32;
    [radius * angle.cos(), height, -radius * angle.sin()]
}

fn ball() -> Parts {
    let mut vertices = Vec::new();
    for up in 0..=UPWARD {
        // From the bottom, at -90 degrees, to the top.
        let angle = std::f32::consts::PI * (up as f32 / UPWARD as f32 - 0.5);
        for step in 0..=AROUND {
            let position = around(step, 0.5 * angle.cos(), 0.5 * angle.sin());
            let uv = [step as f32 / AROUND as f32, 1.0 - up as f32 / UPWARD as f32];
            vertices.push(Vertex { position, uv });
        }
    }
    let mut indices = Vec::new();
    let at = |step, up| up * (AROUND + 1) + step;
    for up in 0..UPWARD {
        for step in 0..AROUND {
            let (a, b, c, d) = (at(step, up), at(step + 1, up), at(step + 1, up + 1), at(step, up + 1));
            // The rows at the two poles are single points: one triangle there, not two.
            if up > 0 {
                indices.extend([a, b, c]);
            }
            if up + 1 < UPWARD {
                indices.extend([a, c, d]);
            }
        }
    }
    (vertices, indices)
}

fn cylinder() -> Parts {
    let mut parts = Parts::default();
    for step in 0..AROUND {
        side(
            &mut parts,
            [around(step, 0.5, -0.5), around(step + 1, 0.5, -0.5), around(step + 1, 0.5, 0.5), around(step, 0.5, 0.5)],
        );
    }
    for (height, turned) in [(0.5, false), (-0.5, true)] {
        let first = parts.0.len() as u32;
        parts.0.push(Vertex { position: [0.0, height, 0.0], uv: [0.5; 2] });
        parts.0.extend((0..AROUND).map(|step| Vertex { position: around(step, 0.5, height), uv: [0.5; 2] }));
        for step in 0..AROUND {
            let (a, b) = (first + 1 + step, first + 1 + (step + 1) % AROUND);
            parts.1.extend(if turned { [first, b, a] } else { [first, a, b] });
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use valkyrie_core::Vec3;

    #[test]
    fn every_triangle_faces_outwards() {
        for (name, (vertices, indices)) in [("box", cube()), ("ball", ball()), ("cylinder", cylinder())] {
            for triangle in indices.as_chunks::<3>().0 {
                let [a, b, c] = triangle.map(|i| Vec3::from_array(vertices[i as usize].position));
                let normal = (b - a).cross(c - a);
                assert!(normal.length() > 1e-6, "{name}: a triangle with no area: {a:?} {b:?} {c:?}");
                // Each shape is convex around its middle.
                assert!(normal.dot(a + b + c) > 0.0, "{name}: {a:?} {b:?} {c:?} faces inwards");
                assert!([a, b, c].iter().all(|p| p.abs().max_element() < 0.5001), "{name}");
            }
        }
        let (vertices, indices) = plane();
        for triangle in indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| Vec3::from_array(vertices[i as usize].position));
            assert!((b - a).cross(c - a).y > 0.0);
        }
    }
}
