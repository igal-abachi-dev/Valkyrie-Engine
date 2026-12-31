//! The visibility buffer on the card of this machine, with the debug layer on, against a small
//! scene whose right answers can be worked out by hand.
//!
//! The eye is 2 m up, 10 m south of the middle, looking north and seeing 90 degrees across, so
//! at a distance of d metres the picture is 2d m wide and d m high.
#![cfg(windows)]

use valkyrie_core::Vec3;
use valkyrie_gpu::{Gpu, Settings};
use valkyrie_render::{Camera, Executor, Geometry, Graph, Instance, MeshId, Meshes, Vertex, Visibility};

const SIZE: [u32; 2] = [256, 128];
const FLOOR: u32 = 1;
const WALL: u32 = 2;
const HIDDEN: u32 = 3;
const BESIDE: u32 = 4;

fn corner(x: f32, y: f32, z: f32) -> Vertex {
    Vertex { position: [x, y, z], uv: [0.0; 2] }
}

/// A floor of 40 m and a box of 1 m, both facing outwards.
fn meshes() -> (Meshes, MeshId, MeshId) {
    let mut meshes = Meshes::new();
    let floor = [(-20.0, 20.0), (20.0, 20.0), (20.0, -20.0), (-20.0, -20.0)].map(|(x, z)| corner(x, 0.0, z));
    let floor = meshes.add(&floor, &[0, 1, 2, 0, 2, 3], false).unwrap();
    let h = 0.5;
    let points = [
        corner(-h, -h, -h),
        corner(h, -h, -h),
        corner(h, h, -h),
        corner(-h, h, -h),
        corner(-h, -h, h),
        corner(h, -h, h),
        corner(h, h, h),
        corner(-h, h, h),
    ];
    let sides: [[u32; 4]; 6] = [[4, 5, 6, 7], [1, 0, 3, 2], [5, 1, 2, 6], [0, 4, 7, 3], [7, 6, 2, 3], [0, 1, 5, 4]];
    let indices: Vec<u32> = sides.iter().flat_map(|&[a, b, c, d]| [a, b, c, a, c, d]).collect();
    let cube = meshes.add(&points, &indices, false).unwrap();
    (meshes, floor, cube)
}

fn scene(floor: MeshId, cube: MeshId) -> Vec<Instance> {
    let mut wall = Instance::new(cube, [0.0, 2.0, 0.0]);
    wall.scale = Vec3::new(6.0, 4.0, 0.5);
    vec![
        Instance::new(floor, [0.0; 3]),
        wall,
        Instance::new(cube, [0.0, 1.0, -5.0]),
        Instance::new(cube, [6.0, 1.0, 0.0]),
    ]
}

fn eye(east: f64) -> Camera {
    Camera::looking_at([east, 2.0, 10.0], [east, 2.0, 0.0], 90.0)
}

fn half(bits: u16) -> f32 {
    let (sign, exponent, rest) = (bits >> 15, (bits >> 10) & 31, f32::from(bits & 1023));
    let size = match exponent {
        0 => rest * 2.0_f32.powi(-24),
        _ => (1.0 + rest / 1024.0) * 2.0_f32.powi(i32::from(exponent) - 15),
    };
    if sign == 1 { -size } else { size }
}

struct Picture {
    ids: Vec<u8>,
    depth: Vec<u8>,
    motion: Vec<u8>,
    drawn: [u32; 2],
}

impl Picture {
    fn at(&self, x: u32, y: u32) -> usize {
        (y * SIZE[0] + x) as usize
    }

    fn instance(&self, x: u32, y: u32) -> u32 {
        u32::from_le_bytes(self.ids[8 * self.at(x, y)..][..4].try_into().unwrap())
    }

    fn depth(&self, x: u32, y: u32) -> f32 {
        f32::from_le_bytes(self.depth[4 * self.at(x, y)..][..4].try_into().unwrap())
    }

    fn motion(&self, x: u32, y: u32) -> [f32; 2] {
        let at = 4 * self.at(x, y);
        [0, 2].map(|o| half(u16::from_le_bytes(self.motion[at + o..][..2].try_into().unwrap())))
    }

    fn shows(&self, instance: u32) -> usize {
        self.ids.as_chunks::<8>().0.iter().filter(|p| p[..4] == instance.to_le_bytes()).count()
    }
}

struct Rig {
    gpu: Gpu,
    visibility: Visibility,
    geometry: Geometry,
    executor: Executor,
    floor: MeshId,
    cube: MeshId,
}

impl Rig {
    fn new() -> Rig {
        Rig::with(|_| Vec::new()).0
    }

    /// With more meshes after the floor and the box.
    fn with(more: impl FnOnce(&mut Meshes) -> Vec<MeshId>) -> (Rig, Vec<MeshId>) {
        let mut gpu = Gpu::open(&Settings { debug: true, ..Settings::default() }).expect("a card");
        let (mut meshes, floor, cube) = meshes();
        let more = more(&mut meshes);
        let geometry = Geometry::upload(&mut gpu, &meshes).unwrap();
        let visibility = Visibility::new(&mut gpu, Visibility::SHADERS).unwrap();
        (Rig { gpu, visibility, geometry, executor: Executor::new(), floor, cube }, more)
    }

    fn draw(&mut self, camera: Camera, instances: &[Instance]) -> Picture {
        let gpu = &mut self.gpu;
        gpu.begin_frame().unwrap();
        let mut graph = Graph::new();
        self.visibility.draw(gpu, &mut graph, &self.geometry, &camera, SIZE, instances).unwrap();
        self.executor.run(gpu, graph).unwrap();
        let pictures = self.visibility.pictures().unwrap();
        let ids = gpu.read_texture(pictures.ids).unwrap();
        let depth = gpu.read_texture(pictures.depth).unwrap();
        let motion = gpu.read_texture(pictures.motion).unwrap();
        let counts = gpu.read_buffer(pictures.counts).unwrap();
        gpu.end_frame().unwrap();
        let counts = gpu.take(counts).unwrap();
        Picture {
            ids: gpu.take(ids).unwrap(),
            depth: gpu.take(depth).unwrap(),
            motion: gpu.take(motion).unwrap(),
            drawn: [0, 4].map(|at| u32::from_le_bytes(counts[at..][..4].try_into().unwrap())),
        }
    }

    fn silent(&mut self) {
        self.gpu.wait_idle().unwrap();
        let said = self.gpu.messages();
        assert!(said.is_empty(), "the debug layer said: {said:#?}");
    }
}

#[test]
fn every_pixel_names_the_nearest_front_face() {
    let mut rig = Rig::new();
    let scene = scene(rig.floor, rig.cube);
    let picture = rig.draw(eye(0.0), &scene);
    assert_eq!(picture.instance(128, 64), WALL);
    // The near side of the wall, 9.75 m away, not the far side at 10.25 m.
    assert!((picture.depth(128, 64) - 0.1 / 9.75).abs() < 1e-6, "{}", picture.depth(128, 64));
    assert_eq!(picture.instance(128, 127), FLOOR);
    assert_eq!(picture.instance(209, 77), BESIDE);
    assert_eq!((picture.instance(0, 0), picture.depth(0, 0)), (0, 0.0));
    assert_eq!(picture.shows(HIDDEN), 0);
    rig.silent();
}

#[test]
fn leaving_out_hidden_clusters_changes_the_work_and_not_the_picture() {
    let mut rig = Rig::new();
    let mut scene = scene(rig.floor, rig.cube);
    // Behind the eye: never drawn.
    scene.push(Instance::new(rig.cube, [0.0, 2.0, 30.0]));
    rig.visibility.occlusion = false;
    let all = rig.draw(eye(0.0), &scene);
    assert_eq!(all.drawn, [4, 0]);
    rig.visibility.occlusion = true;
    let first = rig.draw(eye(0.0), &scene);
    let settled = rig.draw(eye(0.0), &scene);
    assert_eq!(first.drawn, [4, 0], "with nothing from before, everything is drawn");
    assert_eq!(settled.drawn, [3, 0], "the box behind the wall is left out");
    assert!(settled.ids == all.ids && settled.depth == all.depth);
    rig.silent();
}

#[test]
fn what_comes_into_sight_is_drawn_in_that_same_frame() {
    let mut rig = Rig::new();
    let mut scene = scene(rig.floor, rig.cube);
    rig.draw(eye(0.0), &scene);
    assert_eq!(rig.draw(eye(0.0), &scene).drawn, [3, 0]);
    // The wall is taken away: the box behind it was judged hidden by the frame before.
    scene[1].position = [200.0, 2.0, 0.0];
    let picture = rig.draw(eye(0.0), &scene);
    assert_eq!(picture.instance(128, 73), HIDDEN);
    assert_eq!(picture.drawn[1], 1, "by the second pass");
    rig.silent();
}

#[test]
fn motion_says_where_each_surface_was() {
    let mut rig = Rig::new();
    let mut scene = scene(rig.floor, rig.cube);
    rig.draw(eye(0.0), &scene);
    // The eye goes half a metre east, so the wall was this far right of where it is now.
    let picture = rig.draw(eye(0.5), &scene);
    let [x, y] = picture.motion(128, 64);
    assert!((x - 0.5 / 9.75 * 128.0).abs() < 0.05 && y.abs() < 0.05, "{x} {y}");
    assert_eq!(picture.motion(0, 0), [0.0, 0.0], "the sky stays when the eye only moves");
    // A box goes 20 cm east while the eye stands: it was this far left.
    rig.draw(eye(0.5), &scene);
    scene[3].previous_position = scene[3].position;
    scene[3].position[0] += 0.2;
    let picture = rig.draw(eye(0.5), &scene);
    // Its near side, 9.5 m away.
    let [x, y] = picture.motion(200, 77);
    assert_eq!(picture.instance(200, 77), BESIDE);
    assert!((x + 0.2 / 9.5 * 128.0).abs() < 0.05 && y.abs() < 0.05, "{x} {y}");
    rig.silent();
}

#[test]
fn a_far_mesh_is_drawn_coarse() {
    let mut rig = Rig::new();
    // The floor stands in for the box's coarse form: easy to tell apart by the cluster counts.
    let mut near = Instance::new(rig.cube, [0.0, 2.0, 0.0]);
    near.coarse = Some(rig.floor);
    rig.visibility.occlusion = false;
    rig.visibility.coarse_below = 10.0;
    let picture = rig.draw(eye(0.0), &[near]);
    assert!(picture.shows(1) > 0, "about 12 pixels of radius: fine");
    let fine = picture.ids;
    rig.visibility.coarse_below = 20.0;
    assert_ne!(rig.draw(eye(0.0), &[near]).ids, fine);
    rig.silent();
}

#[test]
fn a_stretched_mesh_is_not_taken_to_face_away() {
    // A square tilted 45 degrees, facing up and south.
    let (mut rig, more) = Rig::with(|meshes| {
        let square = [corner(-1.0, -0.5, 0.5), corner(1.0, -0.5, 0.5), corner(1.0, 0.5, -0.5), corner(-1.0, 0.5, -0.5)];
        vec![meshes.add(&square, &[0, 1, 2, 0, 2, 3], false).unwrap()]
    });
    // Ten times as tall, it faces nearly south; the eye, below and south, sees its front.
    let mut tall = Instance::new(more[0], [0.0; 3]);
    tall.scale = Vec3::new(1.0, 10.0, 1.0);
    let camera = Camera::looking_at([0.0, -20.0, 20.0], [0.0; 3], 30.0);
    assert!(rig.draw(camera, &[tall]).shows(1) > 100);
    rig.silent();
}

#[test]
fn a_mirrored_instance_shows_its_near_side() {
    let mut rig = Rig::new();
    let mut mirrored = Instance::new(rig.cube, [0.0, 2.0, 0.0]);
    mirrored.scale = Vec3::new(-1.0, 1.0, 1.0);
    let picture = rig.draw(eye(0.0), &[mirrored]);
    assert_eq!(picture.instance(128, 64), 1);
    assert!((picture.depth(128, 64) - 0.1 / 9.5).abs() < 1e-6, "{}", picture.depth(128, 64));
    rig.silent();
}

#[test]
fn a_coarse_mesh_is_left_out_by_where_it_lies_not_where_the_fine_one_does() {
    // A box 3 m east of the mesh's own middle.
    let (mut rig, more) = Rig::with(|meshes| {
        let square = [corner(2.0, -1.0, 0.0), corner(4.0, -1.0, 0.0), corner(4.0, 1.0, 0.0), corner(2.0, 1.0, 0.0)];
        vec![meshes.add(&square, &[0, 1, 2, 0, 2, 3], false).unwrap()]
    });
    // The fine box would be out of sight to the west; the coarse form is in sight.
    let mut far = Instance::new(rig.cube, [-13.0, 2.0, 0.0]);
    far.coarse = Some(more[0]);
    rig.visibility.coarse_below = 10_000.0;
    assert!(rig.draw(eye(0.0), &[far]).shows(1) > 100);
    rig.silent();
}
