//! Meshes cut into clusters of at most 64 vertices and 124 triangles, the unit that is drawn
//! or left out.

use crate::{ShaderStruct, shader_struct};
use valkyrie_core::{Error, Result, Vec3};

/// Vertices one cluster can hold.
pub const CLUSTER_VERTICES: usize = 64;
/// Triangles one cluster can hold.
pub const CLUSTER_TRIANGLES: usize = 124;

shader_struct! {
    /// A corner of a triangle.
    pub struct Vertex {
        /// In the mesh's own space, in m.
        position: [f32; 3],
        /// Where it lies on its surface's texture.
        uv: [f32; 2],
    }
}

shader_struct! {
    /// A cluster: its bounds, the way its triangles face, and which of the shared lists are its.
    pub struct Cluster {
        /// The middle of its box.
        centre: [f32; 3],
        /// Of a sphere around the middle that holds it.
        radius: f32,
        /// Half the box's sides.
        halves: [f32; 3],
        /// Not used.
        unused: u32,
        /// The middle of the ways its triangles face.
        axis: [f32; 3],
        /// How far they spread around it: it faces wholly away when the direction to it and
        /// `axis` agree by more than this. 2 when it never does, or both sides are seen.
        cutoff: f32,
        /// Its first entry in the list of vertices.
        vertex_first: u32,
        /// Its first triangle, in the mesh set's one list of triangles.
        triangle_first: u32,
        /// Vertices it uses, at most 64.
        vertex_count: u32,
        /// Triangles it holds, at most 124.
        triangle_count: u32,
    }
}

/// One mesh of a [`Meshes`].
///
/// ```
/// use valkyrie_render::{Meshes, Vertex};
///
/// let corner = |x, y| Vertex { position: [x, y, 0.0], uv: [0.0; 2] };
/// let mut meshes = Meshes::new();
/// let id = meshes.add(&[corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0)], &[0, 1, 2], false)?;
/// assert_eq!(meshes.mesh(id).cluster_count, 1);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct MeshId(pub(crate) u32);

/// Where a mesh's clusters are and what holds it.
///
/// ```
/// let range = valkyrie_render::MeshRange::default();
/// assert_eq!(range.cluster_count, 0);
/// ```
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct MeshRange {
    /// Its first cluster.
    pub cluster_first: u32,
    /// How many it has.
    pub cluster_count: u32,
    /// The middle of its box.
    pub centre: [f32; 3],
    /// Of a sphere around the middle that holds it.
    pub radius: f32,
    /// Both faces of its triangles are seen.
    pub two_sided: bool,
    /// Its first index in the list of all meshes' indices: three a triangle, in the order given.
    pub index_first: u32,
    /// How many indices it has.
    pub index_count: u32,
}

/// Meshes being gathered into the few shared lists that the card reads them from.
///
/// ```
/// let meshes = valkyrie_render::Meshes::new();
/// assert_eq!(meshes.triangles(), 0);
/// ```
#[derive(Default)]
pub struct Meshes {
    /// Vertices as the card reads them.
    pub(crate) vertices: Vec<u8>,
    /// Three a triangle, into the vertices of all meshes.
    pub(crate) indices: Vec<u32>,
    pub(crate) clusters: Vec<Cluster>,
    /// For each cluster's own vertices, which of all vertices it is.
    pub(crate) cluster_vertices: Vec<u32>,
    /// Each triangle's corners among its cluster's vertices, 8 bits each.
    pub(crate) cluster_triangles: Vec<u32>,
    pub(crate) ranges: Vec<MeshRange>,
}

fn bad(message: String) -> Error {
    Error::new("render.bad_mesh", message, "give three indices a triangle, each naming a vertex with real numbers")
}

impl Meshes {
    /// No meshes yet.
    ///
    /// ```
    /// let meshes = valkyrie_render::Meshes::new();
    /// ```
    pub fn new() -> Meshes {
        Meshes::default()
    }

    /// Triangles in all meshes together.
    ///
    /// ```
    /// assert_eq!(valkyrie_render::Meshes::new().triangles(), 0);
    /// ```
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    /// Triangles in one mesh.
    ///
    /// ```no_run
    /// # fn count(meshes: &valkyrie_render::Meshes, id: valkyrie_render::MeshId) {
    /// let triangles = meshes.triangles_of(id);
    /// # }
    /// ```
    pub fn triangles_of(&self, id: MeshId) -> usize {
        let range = self.mesh(id);
        let clusters = &self.clusters[range.cluster_first as usize..][..range.cluster_count as usize];
        clusters.iter().map(|c| c.triangle_count as usize).sum()
    }

    /// Clusters in all meshes together.
    ///
    /// ```
    /// assert_eq!(valkyrie_render::Meshes::new().clusters(), 0);
    /// ```
    pub fn clusters(&self) -> usize {
        self.clusters.len()
    }

    /// Where a mesh's clusters are and its bounds.
    ///
    /// ```no_run
    /// # fn size(meshes: &valkyrie_render::Meshes, id: valkyrie_render::MeshId) {
    /// let radius = meshes.mesh(id).radius;
    /// # }
    /// ```
    pub fn mesh(&self, id: MeshId) -> MeshRange {
        self.ranges[id.0 as usize]
    }

    /// Adds a mesh. A front face is one whose corners go round counter-clockwise seen from
    /// outside, as in glTF. `two_sided` says both faces are seen; without it, clusters that
    /// face wholly away are left out and back faces are not drawn.
    ///
    /// ```
    /// use valkyrie_render::{Meshes, Vertex};
    ///
    /// let error = Meshes::new().add(&[], &[0, 1, 2], false).unwrap_err();
    /// assert_eq!(error.code(), "render.bad_mesh");
    /// ```
    pub fn add(&mut self, vertices: &[Vertex], indices: &[u32], two_sided: bool) -> Result<MeshId> {
        let mut bytes = Vec::with_capacity(vertices.len() * Vertex::BYTES);
        vertices.iter().for_each(|v| v.put(&mut bytes));
        self.add_bytes(&bytes, indices, two_sided)
    }

    /// Adds a mesh whose vertices are already as the card reads them: 20 bytes each, five
    /// little-endian floats, position then texture coordinate.
    ///
    /// ```
    /// let mut meshes = valkyrie_render::Meshes::new();
    /// assert!(meshes.add_bytes(&[0; 7], &[], false).is_err());
    /// ```
    pub fn add_bytes(&mut self, vertices: &[u8], indices: &[u32], two_sided: bool) -> Result<MeshId> {
        if !vertices.len().is_multiple_of(Vertex::BYTES) || !indices.len().is_multiple_of(3) || indices.is_empty() {
            return Err(bad(format!("{} bytes of vertices and {} indices", vertices.len(), indices.len())));
        }
        let count = vertices.len() / Vertex::BYTES;
        let read = |i: u32| -> Result<Vec3> {
            let at = i as usize * Vertex::BYTES;
            if i as usize >= count {
                return Err(bad(format!("index {i} names no vertex of {count}")));
            }
            let part =
                |n: usize| f32::from_le_bytes(vertices[at + 4 * n..at + 4 * n + 4].try_into().expect("four bytes"));
            let position = Vec3::new(part(0), part(1), part(2));
            position.is_finite().then_some(position).ok_or_else(|| bad(format!("vertex {i} is not a number")))
        };
        // Checked first, so that a refused mesh leaves nothing behind.
        for &index in indices {
            read(index)?;
        }

        let base = (self.vertices.len() / Vertex::BYTES) as u32;
        let cluster_first = self.clusters.len() as u32;
        let (mut low, mut high) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        let mut own: Vec<u32> = Vec::with_capacity(CLUSTER_VERTICES);
        let mut packed: Vec<u32> = Vec::with_capacity(CLUSTER_TRIANGLES);
        let mut close = |meshes: &mut Meshes, own: &mut Vec<u32>, packed: &mut Vec<u32>| -> Result<()> {
            if packed.is_empty() {
                return Ok(());
            }
            let points = own.iter().map(|&i| read(i)).collect::<Result<Vec<_>>>()?;
            let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for &point in &points {
                (min, max) = (min.min(point), max.max(point));
            }
            (low, high) = (low.min(min), high.max(max));
            let centre = (min + max) * 0.5;
            let radius = points.iter().map(|&p| (p - centre).length()).fold(0.0, f32::max);
            let (axis, cutoff) = if two_sided { (Vec3::ZERO, 2.0) } else { facing(&points, packed) };
            meshes.clusters.push(Cluster {
                centre: centre.to_array(),
                radius,
                halves: ((max - min) * 0.5).to_array(),
                unused: 0,
                axis: axis.to_array(),
                cutoff,
                vertex_first: meshes.cluster_vertices.len() as u32,
                triangle_first: meshes.cluster_triangles.len() as u32,
                vertex_count: own.len() as u32,
                triangle_count: packed.len() as u32,
            });
            meshes.cluster_vertices.extend(own.iter().map(|&i| base + i));
            meshes.cluster_triangles.append(packed);
            own.clear();
            Ok(())
        };
        // In the order given, so that triangle numbers are the same in both lists.
        for triangle in indices.as_chunks::<3>().0 {
            let fresh = (0..3).filter(|&k| !own.contains(&triangle[k]) && !triangle[..k].contains(&triangle[k]));
            if own.len() + fresh.count() > CLUSTER_VERTICES || packed.len() == CLUSTER_TRIANGLES {
                close(self, &mut own, &mut packed)?;
            }
            let mut corners = 0;
            for (k, &index) in triangle.iter().enumerate() {
                let at = own.iter().position(|&i| i == index).unwrap_or_else(|| {
                    own.push(index);
                    own.len() - 1
                });
                corners |= (at as u32) << (8 * k);
            }
            packed.push(corners);
        }
        close(self, &mut own, &mut packed)?;

        self.vertices.extend_from_slice(vertices);
        let index_first = self.indices.len() as u32;
        self.indices.extend(indices.iter().map(|&i| base + i));
        let centre = (low + high) * 0.5;
        self.ranges.push(MeshRange {
            cluster_first,
            cluster_count: self.clusters.len() as u32 - cluster_first,
            centre: centre.to_array(),
            radius: (high - centre).length(),
            two_sided,
            index_first,
            index_count: indices.len() as u32,
        });
        Ok(MeshId(self.ranges.len() as u32 - 1))
    }
}

/// The middle of the directions the triangles face, and the cutoff for leaving them out.
fn facing(points: &[Vec3], packed: &[u32]) -> (Vec3, f32) {
    let normals: Vec<Vec3> = packed
        .iter()
        .filter_map(|&t| {
            let [a, b, c] = [0, 8, 16].map(|shift| points[((t >> shift) & 255) as usize]);
            (b - a).cross(c - a).try_normalize()
        })
        .collect();
    let Some(axis) = normals.iter().fold(Vec3::ZERO, |sum, &n| sum + n).try_normalize() else {
        return (Vec3::ZERO, 2.0);
    };
    let spread = normals.iter().map(|&n| n.dot(axis)).fold(1.0_f32, f32::min);
    // Near a right angle and beyond, some triangle can always be seen.
    if spread <= 0.1 { (axis, 2.0) } else { (axis, (1.0 - spread * spread).sqrt()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(side: u32) -> (Vec<Vertex>, Vec<u32>) {
        let vertices = (0..=side)
            .flat_map(|y| (0..=side).map(move |x| Vertex { position: [x as f32, y as f32, 0.0], uv: [0.0; 2] }))
            .collect();
        let at = |x, y| y * (side + 1) + x;
        let indices = (0..side)
            .flat_map(|y| {
                (0..side).flat_map(move |x| {
                    [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)]
                })
            })
            .collect();
        (vertices, indices)
    }

    #[test]
    fn every_triangle_is_in_one_cluster_within_the_limits_and_in_order() {
        let (vertices, indices) = grid(40);
        let mut meshes = Meshes::new();
        meshes.add(&vertices, &indices, false).unwrap();
        // A second mesh: its indices move past the first one's vertices.
        let second = meshes.add(&vertices, &indices, false).unwrap();
        assert_eq!(meshes.triangles(), 2 * 3200);
        assert_eq!(meshes.cluster_triangles.len(), meshes.triangles());
        let mut next = 0;
        for cluster in &meshes.clusters {
            assert!(cluster.vertex_count as usize <= CLUSTER_VERTICES);
            assert!((1..=CLUSTER_TRIANGLES as u32).contains(&cluster.triangle_count));
            assert_eq!(cluster.triangle_first, next);
            next += cluster.triangle_count;
            for t in cluster.triangle_first..next {
                for k in 0..3 {
                    let local = (meshes.cluster_triangles[t as usize] >> (8 * k)) & 255;
                    assert!(local < cluster.vertex_count);
                    let global = meshes.cluster_vertices[(cluster.vertex_first + local) as usize];
                    assert_eq!(global, meshes.indices[(3 * t + k) as usize]);
                }
            }
            // Flat and facing +z: it is left out from behind only.
            assert!(cluster.axis == [0.0, 0.0, 1.0] && cluster.cutoff < 0.01, "{cluster:?}");
        }
        let range = meshes.mesh(second);
        assert_eq!(range.cluster_first + range.cluster_count, meshes.clusters() as u32);
        assert_eq!(range.centre, [20.0, 20.0, 0.0]);
        // A row by row order gives about 60 triangles a cluster.
        assert!(meshes.clusters() <= 2 * 3200 / 55, "clusters are well filled: {}", meshes.clusters());
    }

    #[test]
    fn a_refused_mesh_leaves_nothing_behind() {
        let (vertices, mut indices) = grid(2);
        indices[5] = 99;
        let mut meshes = Meshes::new();
        assert_eq!(meshes.add(&vertices, &indices, false).unwrap_err().code(), "render.bad_mesh");
        assert_eq!((meshes.triangles(), meshes.clusters(), meshes.vertices.len()), (0, 0, 0));
    }

    #[test]
    fn what_faces_both_ways_is_never_left_out() {
        let (vertices, indices) = grid(1);
        let mut meshes = Meshes::new();
        // The two triangles the other way round each.
        let both = [indices[0], indices[1], indices[2], indices[3], indices[5], indices[4]];
        meshes.add(&vertices, &both, false).unwrap();
        assert_eq!(meshes.clusters[0].cutoff, 2.0);
        meshes.add(&vertices, &indices, true).unwrap();
        assert_eq!(meshes.clusters[1].cutoff, 2.0);
    }
}
