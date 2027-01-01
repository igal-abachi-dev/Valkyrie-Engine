//! Where the eye is and what is placed before it. Places are in 64 bits; what goes to the card
//! is measured from the eye, in 32.

use crate::Material;
use crate::{MeshId, shader_struct};
use valkyrie_core::{Quat, Vec3};

/// The eye.
///
/// ```
/// use valkyrie_render::Camera;
///
/// let camera = Camera::looking_at([0.0, 2.0, 0.0], [0.0, 2.0, -10.0], 90.0);
/// assert_eq!(camera.forward, [0.0, 0.0, -1.0].into());
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Camera {
    /// East, up and south from the world's centre, in m.
    pub position: [f64; 3],
    /// The way it looks: of length 1.
    pub forward: Vec3,
    /// The angle it sees from left to right, in degrees: 1 to 170.
    pub fov_degrees: f32,
    /// Nothing nearer than this is drawn, in m; above 0.
    pub near: f32,
}

impl Camera {
    /// An eye at `position` looking at `target`, seeing `fov_degrees` from left to right.
    ///
    /// ```
    /// use valkyrie_render::Camera;
    ///
    /// assert_eq!(Camera::looking_at([1.0; 3], [1.0; 3], 74.0).forward.length(), 1.0);
    /// ```
    pub fn looking_at(position: [f64; 3], target: [f64; 3], fov_degrees: f32) -> Camera {
        let way = [0, 1, 2].map(|i| (target[i] - position[i]) as f32);
        let forward = Vec3::from_array(way).try_normalize().unwrap_or(Vec3::NEG_Z);
        Camera { position, forward, fov_degrees, near: 0.1 }
    }

    /// The place in the world that a pixel of a picture `size` wide and high shows, at
    /// `distance` metres along the view.
    ///
    /// ```
    /// use valkyrie_render::Camera;
    ///
    /// let camera = Camera::looking_at([0.0, 2.0, 0.0], [0.0, 2.0, -10.0], 90.0);
    /// let ahead = camera.point([101, 101], [50, 50], 5.0);
    /// assert!((ahead[2] + 5.0).abs() < 1e-6 && ahead[0].abs() < 1e-6);
    /// ```
    pub fn point(&self, size: [u32; 2], pixel: [u32; 2], distance: f32) -> [f64; 3] {
        let (right, up, forward) = self.basis(size[0], size[1]);
        let along = |i: usize| (pixel[i] as f32 + 0.5) / size[i].max(1) as f32 * 2.0 - 1.0;
        let ray = forward + right * along(0) - up * along(1);
        let ray = ray.to_array();
        [0, 1, 2].map(|i| self.position[i] + f64::from(ray[i]) * f64::from(distance))
    }

    /// Right, up and forward; right and up as long as half the picture is wide and high at a
    /// distance of 1.
    pub(crate) fn basis(&self, width: u32, height: u32) -> (Vec3, Vec3, Vec3) {
        let forward = self.forward.normalize_or(Vec3::NEG_Z);
        // Looking straight up or down, north is the top.
        let up = if forward.y.abs() > 0.999 { Vec3::NEG_Z } else { Vec3::Y };
        let right = forward.cross(up).normalize();
        let up = right.cross(forward);
        let half_width = (self.fov_degrees.clamp(1.0, 170.0).to_radians() * 0.5).tan();
        let half_height = half_width * height as f32 / width.max(1) as f32;
        (right * half_width, up * half_height, forward)
    }
}

/// One placed copy of a mesh.
///
/// ```no_run
/// use valkyrie_render::{Instance, MeshId};
///
/// # fn place(mesh: MeshId) {
/// let crate_ = Instance::new(mesh, [4.0, 0.0, -2.0]);
/// assert_eq!(crate_.previous_position, crate_.position);
/// # }
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Instance {
    /// What.
    pub mesh: MeshId,
    /// A mesh with fewer triangles to draw instead when it is small on screen.
    pub coarse: Option<MeshId>,
    /// Where, in m.
    pub position: [f64; 3],
    /// How it is turned.
    pub rotation: Quat,
    /// Size along each axis, above 0.
    pub scale: Vec3,
    /// Where it was a frame ago, in m: what its motion is worked out from.
    pub previous_position: [f64; 3],
    /// How it was turned a frame ago.
    pub previous_rotation: Quat,
    /// What it is made of.
    pub material: Material,
    /// Which of the variations of its material this one shows; any number.
    pub variation: u32,
}

impl Instance {
    /// A copy that stands still at `position`, not turned or scaled.
    ///
    /// ```no_run
    /// # fn place(mesh: valkyrie_render::MeshId) {
    /// let one = valkyrie_render::Instance::new(mesh, [0.0; 3]);
    /// # }
    /// ```
    pub fn new(mesh: MeshId, position: [f64; 3]) -> Instance {
        Instance {
            mesh,
            coarse: None,
            position,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            previous_position: position,
            previous_rotation: Quat::IDENTITY,
            material: Material::default(),
            variation: 0,
        }
    }
}

shader_struct! {
    /// The eye of one frame, measured from this frame's eye.
    pub struct View {
        eye: [f32; 4],
        right: [f32; 4],
        up: [f32; 4],
        forward: [f32; 4],
    }
}

shader_struct! {
    /// What every pass of the visibility buffer is told.
    pub struct Frame {
        view: View,
        previous: View,
        planes: [[f32; 4]; 5],
        width: u32,
        height: u32,
        near_plane: f32,
        occlusion: u32,
        has_history: u32,
        pyramid_levels: u32,
        pyramid_now: u32,
        pyramid_before: u32,
        instances: u32,
        clusters: u32,
        cluster_vertices: u32,
        cluster_triangles: u32,
        vertices: u32,
        counts: u32,
        indices: u32,
        pyramid: [[u32; 4]; 16],
    }
}

shader_struct! {
    /// One placed mesh, as the card reads it.
    pub struct Placed {
        rows: [[f32; 4]; 3],
        previous: [[f32; 4]; 3],
        cluster_first: u32,
        cluster_count: u32,
        largest_scale: f32,
        flags: u32,
        material: u32,
        variation: u32,
        cut: u32,
        cut_tile: f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decals::DecalRow;
    use crate::lights::{EmitterRow, FogRow, LampRow, Scene};
    use crate::material::MaterialRow;
    use crate::{Cluster, ShaderStruct, Vertex, header};

    #[test]
    fn the_shaders_declarations_are_those_made_from_these() {
        let structures = [
            Vertex::hlsl(),
            Cluster::hlsl(),
            Placed::hlsl(),
            View::hlsl(),
            Frame::hlsl(),
            MaterialRow::hlsl(),
            Scene::hlsl(),
            LampRow::hlsl(),
            DecalRow::hlsl(),
            EmitterRow::hlsl(),
            FogRow::hlsl(),
        ];
        let made = header("frame", &structures);
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/shaders/frame.hlsli");
        if std::env::var_os("VALKYRIE_BLESS").is_some() {
            std::fs::write(path, &made).unwrap();
        }
        let kept = std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
        assert_eq!(kept, made, "run with VALKYRIE_BLESS=1 and review the change");
    }

    #[test]
    fn right_is_east_when_facing_north() {
        let camera = Camera::looking_at([0.0; 3], [0.0, 0.0, -1.0], 90.0);
        let (right, up, _) = camera.basis(200, 100);
        assert!(right.distance(Vec3::X) < 1e-6 && up.distance(Vec3::Y * 0.5) < 1e-6, "{right:?} {up:?}");
        let down = Camera::looking_at([0.0; 3], [0.0, -5.0, 0.0], 90.0).basis(100, 100);
        assert!(down.0.distance(Vec3::X) < 1e-6 && down.1.distance(Vec3::NEG_Z) < 1e-6, "{down:?}");
    }
}
