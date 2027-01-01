//! The speed of the whole frame on spike 9's Tel Aviv city (M6-10). Not a test of anything:
//! `cargo xtask bench frame` runs it five times and holds the numbers to the limits. It lives
//! here because only the crate itself can give the frame meshes other than the four shapes.
//!
//! The city is what spike 9 made: `city.bin` from its `build_city.py` and the surface pictures
//! its `fetch_assets.py` downloaded, unpacked by `spike9_textures.py` beside this file. It is
//! **not the same frame** as the spike's: the engine has no procedural windows, road markings or
//! lit windows (walls get a window texture), cars and people are plain boxes, there is no
//! skinning, physics or streaming, and the whole city is loaded at once.
//!
//! `VALKYRIE_BENCH_SHOTS=folder` also saves a picture of each view, and `VALKYRIE_BENCH_DEBUG=1`
//! runs a few frames under the debug layer instead of measuring.

use super::*;
use crate::{Instance, Lamp, MeshId, Sky, daylight};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;
use valkyrie_core::{Quat, Vec3};

const SIZE: [u32; 2] = [2560, 1440];
/// Frames drawn before measuring, and frames measured: ten seconds of flight at 60 a second.
const SETTLE: u32 = 120;
const FRAMES: u32 = 600;
/// The spike's flights, in m/s.
const SPEED: f32 = 8.0;
/// Horizontal angle of the spike's eye, in degrees.
const FOV: f32 = 73.74;
/// Nearer than this a chunk is drawn fine, in m.
const COARSE_BELOW: f32 = 400.0;

struct Reader {
    bytes: Vec<u8>,
    at: usize,
}

impl Reader {
    fn take(&mut self, count: usize) -> &[u8] {
        let taken = &self.bytes[self.at..self.at + count];
        self.at += count;
        taken
    }

    fn word(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().expect("four bytes"))
    }

    fn long(&mut self) -> u64 {
        u64::from_le_bytes(self.take(8).try_into().expect("eight bytes"))
    }

    fn real(&mut self) -> f32 {
        f32::from_bits(self.word())
    }
}

/// A path on the ground, walked at a steady speed and round again at its end.
struct Route {
    points: Vec<[f32; 2]>,
    at: Vec<f32>,
    speed: f32,
    offset: f32,
}

impl Route {
    fn new(points: Vec<[f32; 2]>, speed: f32, offset: f32) -> Route {
        let mut at = vec![0.0];
        for pair in points.windows(2) {
            let step = (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]);
            at.push(at[at.len() - 1] + step);
        }
        Route { points, at, speed, offset }
    }

    fn length(&self) -> f32 {
        *self.at.last().expect("a start")
    }

    /// The place `along` m from the start, and the way the path runs there.
    fn sample(&self, along: f32) -> ([f32; 2], [f32; 2]) {
        let along = along.rem_euclid(self.length().max(1e-3));
        let next = self.at.partition_point(|&a| a <= along).clamp(1, self.points.len() - 1);
        let (a, b) = (self.points[next - 1], self.points[next]);
        let span = (self.at[next] - self.at[next - 1]).max(1e-6);
        let share = ((along - self.at[next - 1]) / span).clamp(0.0, 1.0);
        let way = [(b[0] - a[0]) / span, (b[1] - a[1]) / span];
        ([a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share], way)
    }
}

/// One chunk's triangles, fine or coarse: 20 bytes a vertex, three indices and one material
/// word a triangle.
struct Soup<'a> {
    vertices: &'a [u8],
    indices: &'a [u8],
    materials: &'a [u8],
}

fn word_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[4 * at..4 * at + 4].try_into().expect("four bytes"))
}

/// What the spike's shader would have made of a triangle: a number for [`ground`].
fn group_of(soup: &Soup<'_>, triangle: usize) -> u32 {
    let word = word_at(soup.materials, triangle);
    let (kind, variant) = (word & 255, word >> 8);
    match kind {
        // Walls keep four of their colours.
        3 => 100 + (variant & 3),
        // The shore: the spike stored the distance into the sea and into the beach as uv.
        25 => {
            let corner = word_at(soup.indices, 3 * triangle) as usize;
            let uv = |n: usize| f32::from_bits(word_at(soup.vertices, 5 * corner + 3 + n));
            if uv(0) > 0.0 {
                18
            } else if uv(1) > 0.0 || uv(0) > -5.0 {
                20
            } else {
                0
            }
        }
        28 => 18,
        other => other,
    }
}

/// Splits a chunk by material, as the engine takes one material an instance.
fn meshes_of(meshes: &mut Meshes, soup: &Soup<'_>) -> BTreeMap<u32, MeshId> {
    let mut parts: BTreeMap<u32, (Vec<u8>, Vec<u32>, Vec<u32>)> = BTreeMap::new();
    let vertex_count = soup.vertices.len() / 20;
    for triangle in 0..soup.materials.len() / 4 {
        let group = group_of(soup, triangle);
        let (vertices, indices, moved) =
            parts.entry(group).or_insert_with(|| (Vec::new(), Vec::new(), vec![u32::MAX; vertex_count]));
        for corner in 0..3 {
            let old = word_at(soup.indices, 3 * triangle + corner) as usize;
            if moved[old] == u32::MAX {
                moved[old] = (vertices.len() / 20) as u32;
                let mut vertex: [u8; 20] = soup.vertices[20 * old..20 * old + 20].try_into().expect("a vertex");
                // Walls and towers hold metres along and up; their window texture has 4 by 4
                // windows.
                let cell = match group {
                    100..=103 => Some([2.9 * 4.0, 3.2 * 4.0]),
                    4 => Some([1.5 * 4.0, 3.6 * 4.0]),
                    _ => None,
                };
                if let Some([wide, tall]) = cell {
                    for (n, size) in [(3, wide), (4, -tall)] {
                        let metres = f32::from_le_bytes(vertex[4 * n..4 * n + 4].try_into().expect("four"));
                        vertex[4 * n..4 * n + 4].copy_from_slice(&(metres / size).to_le_bytes());
                    }
                }
                vertices.extend_from_slice(&vertex);
            }
            indices.push(moved[old]);
        }
    }
    parts
        .into_iter()
        .map(|(group, (vertices, indices, _))| (group, meshes.add_bytes(&vertices, &indices, true).expect("a mesh")))
        .collect()
}

/// A mesh built of small parts, for the props.
#[derive(Default)]
struct Built {
    vertices: Vec<u8>,
    indices: Vec<u32>,
}

impl Built {
    fn point(&mut self, position: Vec3, uv: [f32; 2]) -> u32 {
        let number = (self.vertices.len() / 20) as u32;
        for value in [position.x, position.y, position.z, uv[0], uv[1]] {
            self.vertices.extend_from_slice(&value.to_le_bytes());
        }
        number
    }

    fn quad(&mut self, corners: [Vec3; 4]) {
        let at: Vec<u32> = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
            .into_iter()
            .zip(corners)
            .map(|(uv, corner)| self.point(corner, uv))
            .collect();
        self.indices.extend([at[0], at[1], at[2], at[0], at[2], at[3]]);
    }

    /// A lumpy ball of `rings` by `around` steps, as the spike's tree crowns are.
    fn ball(&mut self, centre: Vec3, radius: f32, rings: u32, around: u32) {
        let first = (self.vertices.len() / 20) as u32;
        for ring in 0..=rings {
            let down = std::f32::consts::PI * ring as f32 / rings as f32;
            for step in 0..=around {
                let turn = std::f32::consts::TAU * step as f32 / around as f32;
                let lump = 1.0 + 0.3 * ((ring * 7 + step % around * 13) % 5) as f32 / 5.0 - 0.15;
                let way = Vec3::new(down.sin() * turn.cos(), down.cos(), down.sin() * turn.sin());
                self.point(centre + way * (radius * lump), [step as f32, ring as f32]);
            }
        }
        for ring in 0..rings {
            for step in 0..around {
                let a = first + ring * (around + 1) + step;
                let b = a + around + 1;
                self.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
    }

    fn cuboid(&mut self, low: Vec3, high: Vec3) {
        let corner = |x: bool, y: bool, z: bool| {
            Vec3::new(if x { high.x } else { low.x }, if y { high.y } else { low.y }, if z { high.z } else { low.z })
        };
        let (f, t) = (false, true);
        for face in [
            [corner(f, f, t), corner(t, f, t), corner(t, t, t), corner(f, t, t)],
            [corner(t, f, f), corner(f, f, f), corner(f, t, f), corner(t, t, f)],
            [corner(t, f, t), corner(t, f, f), corner(t, t, f), corner(t, t, t)],
            [corner(f, f, f), corner(f, f, t), corner(f, t, t), corner(f, t, f)],
            [corner(f, t, t), corner(t, t, t), corner(t, t, f), corner(f, t, f)],
        ] {
            self.quad(face);
        }
    }

    fn add_to(&self, meshes: &mut Meshes) -> MeshId {
        meshes.add_bytes(&self.vertices, &self.indices, true).expect("a mesh")
    }
}

/// A texture of 4 by 4 windows, colour and surface, 256 texels a side. `pane` is the share of a
/// cell a window covers, from and to, along and up.
fn facade(wall: [u8; 3], glass: [u8; 3], pane: [[f32; 2]; 2]) -> [Vec<u8>; 2] {
    let (mut colour, mut surface) = (Vec::new(), Vec::new());
    for y in 0..256 {
        for x in 0..256 {
            let inside = |n: u32, [from, to]: [f32; 2]| {
                let share = (n % 64) as f32 / 64.0;
                share >= from && share < to
            };
            let window = inside(x, pane[0]) && inside(y, pane[1]);
            let [r, g, b] = if window { glass } else { wall };
            colour.extend([r, g, b, 255]);
            surface.extend([255, if window { 12 } else { 200 }, 0, 255]);
        }
    }
    [colour, surface]
}

/// A card of leaves with holes between them.
fn leaves() -> Vec<u8> {
    let mut texels = Vec::new();
    for y in 0..128_u32 {
        for x in 0..128_u32 {
            // Round spots, some shifted, cover about half.
            let (cx, cy) = ((x + (y / 16) * 7) % 16, y % 16);
            let solid = (cx as i32 - 8).pow(2) + (cy as i32 - 8).pow(2) < 44;
            texels.extend([60, 110 + ((x / 16 + y / 16) % 3) as u8 * 20, 40, if solid { 255 } else { 0 }]);
        }
    }
    texels
}

struct Scene {
    still: Vec<Instance>,
    /// Crowns of leaf cards, drawn for the view with cut-outs instead of the solid ones.
    cut_crowns: Vec<Instance>,
    solid_crowns: Vec<Instance>,
    movers: Vec<(Route, Instance)>,
    lamps: Vec<Lamp>,
    tour: Route,
    trees: Vec<[f32; 2]>,
    cube: MeshId,
}

fn data_folder() -> PathBuf {
    let local = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default());
    std::env::var_os("VALKYRIE_SPIKE9").map_or_else(|| local.join("valkyrie-spikes/data"), PathBuf::from)
}

fn read(path: PathBuf, made_by: &str) -> Vec<u8> {
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}; {made_by}", path.display()))
}

fn load(drawer: &mut Drawer) -> Result<Scene> {
    let local = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default());
    let texels = read(
        local.join("valkyrie/bench-data/spike9-textures.bin"),
        "make it with `python -I crates/valkyrie-render/src/offscreen/spike9_textures.py <spike data> <this file>`",
    );
    let (gpu, shading) = (&mut drawer.gpu, &mut drawer.shading);
    let mut add = |kind, side: u32, texels: &[u8]| shading.add_texture(gpu, kind, side, side, texels);
    let mut surfaces = Vec::new();
    assert_eq!(texels.len(), 11 * 3 * 1024 * 1024 * 4, "eleven surfaces of three maps");
    for maps in texels.chunks(3 * 1024 * 1024 * 4) {
        let mut kinds = maps.chunks(1024 * 1024 * 4);
        let mut next = |kind| add(kind, 1024, kinds.next().expect("three maps"));
        surfaces.push([next(TextureKind::Colour)?, next(TextureKind::Normal)?, next(TextureKind::Surface)?]);
    }
    let window = [[0.24, 0.74], [0.34, 0.80]];
    let [wall_colour, wall_surface] = facade([215, 210, 195], [28, 34, 44], window);
    let [tower_colour, tower_surface] = facade([150, 155, 165], [20, 32, 48], [[0.14, 1.0], [0.10, 0.92]]);
    let wall = [add(TextureKind::Colour, 256, &wall_colour)?, add(TextureKind::Surface, 256, &wall_surface)?];
    let tower = [add(TextureKind::Colour, 256, &tower_colour)?, add(TextureKind::Surface, 256, &tower_surface)?];
    let leaf = add(TextureKind::Colour, 128, &leaves())?;

    // The spike's order: plaster, painted, concrete, brick, asphalt, pavement, sand, grass,
    // roof, metal, planks.
    let textured = |number: usize, metres: f32, colour: [f32; 3]| {
        let [colour_map, normal_map, surface_map] = surfaces[number].map(Some);
        Material {
            colour,
            roughness: 1.0,
            metal: 1.0,
            colour_map,
            normal_map,
            surface_map,
            tile: metres,
            ..Material::default()
        }
    };
    let plain = |colour: [f32; 3], roughness: f32| Material { colour, roughness, ..Material::default() };
    let glassed = |[colour_map, surface_map]: [TextureId; 2], colour: [f32; 3]| Material {
        colour,
        roughness: 1.0,
        colour_map: Some(colour_map),
        surface_map: Some(surface_map),
        ..Material::default()
    };
    let walls = [[0.95, 0.92, 0.84], [0.87, 0.76, 0.58], [1.0, 0.98, 0.94], [0.79, 0.55, 0.47]];
    let ground = |group: u32| match group {
        0 => textured(5, 3.0, [0.75; 3]),
        1 => textured(4, 3.0, [1.0; 3]),
        2 => textured(5, 2.0, [1.0, 0.86, 0.8]),
        16 => textured(4, 3.0, [0.33, 1.0, 0.58]),
        100..=103 => glassed(wall, walls[(group - 100) as usize]),
        4 => glassed(tower, [0.8, 0.85, 0.95]),
        18 => Material { colour: [0.006, 0.035, 0.045], roughness: 0.02, waves: 0.4, ..Material::default() },
        19 => textured(2, 2.5, [0.7; 3]),
        20 => textured(6, 2.5, [1.0; 3]),
        21 => textured(10, 1.8, [1.0; 3]),
        _ => textured(2, 2.5, [1.0; 3]),
    };

    let mut reader = Reader { bytes: read(data_folder().join("city.bin"), "spike 9's build_city.py makes it"), at: 0 };
    assert_eq!(reader.word(), 0x3159_5443, "a city file of spike 9");
    let [chunks, props, lamps, cars, people, bikes, best]: [usize; 7] = std::array::from_fn(|_| reader.word() as usize);
    let table: Vec<[(usize, usize, usize); 2]> = (0..chunks)
        .map(|_| {
            let fine = (reader.long() as usize, reader.word() as usize, reader.word() as usize);
            [fine, (reader.long() as usize, reader.word() as usize, reader.word() as usize)]
        })
        .collect();
    let lamps: Vec<Lamp> = (0..lamps)
        .map(|_| {
            let [x, y, z, radius, r, g, b, _] = std::array::from_fn(|_| reader.real());
            let most = r.max(g).max(b).max(1e-3);
            Lamp {
                position: [x, y, z].map(f64::from),
                colour: [r / most, g / most, b / most],
                strength: 25.0 * most / 45.0,
                reach: radius,
                size: 0.2,
                ..Lamp::default()
            }
        })
        .collect();
    let mut routes: Vec<Vec<Route>> = [cars, people, bikes]
        .map(|count| {
            (0..count)
                .map(|_| {
                    let points = reader.word() as usize;
                    let (speed, offset) = (reader.real(), reader.real());
                    Route::new((0..points).map(|_| [reader.real(), reader.real()]).collect(), speed, offset)
                })
                .collect()
        })
        .into();
    let tour = Route::new((0..best).map(|_| [reader.real(), reader.real()]).collect(), SPEED, 0.0);
    let placed: Vec<(u32, [f32; 5])> =
        (0..props).map(|_| (reader.word(), std::array::from_fn(|_| reader.real()))).collect();

    let mut meshes = Meshes::new();
    drawer.shapes = Shapes::add_to(&mut meshes)?;
    let mut still = Vec::new();
    for [fine, coarse] in table {
        let soup = |(at, vertices, triangles): (usize, usize, usize)| {
            let bytes = &reader.bytes[at..at + vertices * 20 + triangles * 16];
            let (vertices, rest) = bytes.split_at(vertices * 20);
            let (indices, materials) = rest.split_at(triangles * 12);
            Soup { vertices, indices, materials }
        };
        let coarse = if coarse.2 > 0 { meshes_of(&mut meshes, &soup(coarse)) } else { BTreeMap::new() };
        if fine.2 == 0 {
            continue;
        }
        for (group, mesh) in meshes_of(&mut meshes, &soup(fine)) {
            let mut instance = Instance::new(mesh, [0.0; 3]);
            instance.coarse = coarse.get(&group).copied();
            instance.material = ground(group);
            still.push(instance);
        }
    }

    // Props, after the spike's own: a trunk and nine balls for a tree, a trunk and fronds for a
    // palm.
    let cube = drawer.shapes.mesh(Shape::Box);
    let mut trunk = Built::default();
    trunk.cuboid(Vec3::new(-0.16, 0.0, -0.16), Vec3::new(0.16, 3.2, 0.16));
    let mut crown = Built::default();
    crown.ball(Vec3::new(0.0, 4.4, 0.0), 1.4, 7, 10);
    let mut cards = Built::default();
    for k in 0..9_u32 {
        let turn = 2.4 * k as f32;
        let centre = if k == 8 {
            Vec3::new(0.0, 4.4, 0.0)
        } else {
            Vec3::new(1.25 * turn.cos(), 3.6 + 0.28 * (k % 5) as f32, 1.25 * turn.sin())
        };
        if k < 8 {
            crown.ball(centre, 0.8, 5, 7);
        }
        // Three crossed cards where the solid tree has a ball.
        let size = if k == 8 { 1.5 } else { 0.9 };
        for side in 0..3 {
            let (sin, cos) = (std::f32::consts::PI * side as f32 / 3.0 + turn).sin_cos();
            let (along, up) = (Vec3::new(cos * size, 0.0, sin * size), Vec3::new(0.0, size, 0.0));
            cards.quad([centre - along - up, centre + along - up, centre + along + up, centre - along + up]);
        }
    }
    let mut palm_trunk = Built::default();
    palm_trunk.cuboid(Vec3::new(-0.2, 0.0, -0.2), Vec3::new(0.2, 7.5, 0.2));
    let mut fronds = Built::default();
    for k in 0..9 {
        let (s, c) = (std::f32::consts::TAU * k as f32 / 9.0).sin_cos();
        let mut last = [Vec3::new(0.0, 7.5, 0.0); 2];
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            let (out, y) = (t * 3.0, 7.5 + 1.6 * t - 2.6 * t * t);
            let wide = 0.45 * (std::f32::consts::PI * t.min(0.92)).sin();
            let next = [
                Vec3::new(c * out - s * wide, y, s * out + c * wide),
                Vec3::new(c * out + s * wide, y, s * out - c * wide),
            ];
            fronds.quad([last[0], last[1], next[1], next[0]]);
            last = next;
        }
    }
    let [trunk, crown, cards, palm_trunk, fronds] =
        [trunk, crown, cards, palm_trunk, fronds].map(|built| built.add_to(&mut meshes));

    let bark = textured(10, 1.2, [0.6; 3]);
    let green = plain([0.08, 0.17, 0.04], 0.9);
    let holed = Material { colour_map: Some(leaf), cutout: true, roughness: 0.9, ..Material::default() };
    let (mut solid_crowns, mut cut_crowns, mut trees) = (Vec::new(), Vec::new(), Vec::new());
    for (number, &(kind, [x, y, z, yaw, scale])) in placed.iter().enumerate() {
        let standing = |mesh: MeshId, material: Material, size: [f32; 3], up: f32| {
            let mut instance = Instance::new(mesh, [x, y + up * scale, z].map(f64::from));
            instance.rotation = Quat::from_rotation_y(yaw);
            instance.previous_rotation = instance.rotation;
            instance.scale = Vec3::from_array(size) * scale;
            instance.material = material;
            instance.variation = number as u32;
            instance
        };
        match kind {
            0 => {
                trees.push([x, z]);
                still.push(standing(trunk, bark, [1.0; 3], 0.0));
                solid_crowns.push(standing(crown, green, [1.0; 3], 0.0));
                cut_crowns.push(standing(cards, holed, [1.0; 3], 0.0));
            }
            1 => {
                trees.push([x, z]);
                still.push(standing(palm_trunk, bark, [1.0; 3], 0.0));
                still.push(standing(fronds, green, [1.0; 3], 0.0));
            }
            2 => still.push(standing(cube, plain([0.6, 0.62, 0.65], 0.4), [0.84, 1.55, 0.84], 0.78)),
            3 => still.push(standing(cube, plain([0.03, 0.05, 0.12], 0.12), [1.8, 0.08, 1.35], 0.6)),
            4 => still.push(standing(cube, plain([0.3, 0.45, 0.5], 0.2), [4.0, 0.8, 4.0], 0.4)),
            5 | 6 => still.push(standing(cube, plain([0.8, 0.8, 0.82], 0.3), [6.0, 1.0, 2.2], 0.5)),
            _ => still.push(standing(cube, plain([0.7, 0.2, 0.12], 0.8), [2.4, 0.1, 2.4], 2.2)),
        }
    }

    // Cars, people and bicycles as boxes, moving on the spike's routes.
    let mut movers = Vec::new();
    let sizes = [[1.8, 1.4, 4.4], [0.45, 1.7, 0.3], [0.5, 1.2, 1.7]];
    let paints = [[0.5, 0.5, 0.52], [0.04, 0.04, 0.05], [0.4, 0.03, 0.02], [0.03, 0.1, 0.35]];
    for (set, size) in routes.drain(..).zip(sizes) {
        for route in set.into_iter().filter(|r| r.points.len() > 1) {
            let mut instance = Instance::new(cube, [0.0; 3]);
            instance.scale = Vec3::from_array(size);
            instance.material = plain(paints[movers.len() % 4], 0.35);
            movers.push((route, instance));
        }
    }

    let city = Geometry::upload(&mut drawer.gpu, &meshes)?;
    std::mem::replace(&mut drawer.geometry, city).destroy(&mut drawer.gpu)?;
    drawer.visibility.coarse_below = COARSE_BELOW;
    Ok(Scene { still, cut_crowns, solid_crowns, movers, lamps, tour, trees, cube })
}

/// One of the reference views.
struct View {
    name: &'static str,
    hour: f32,
    /// Towards the sun or the moon, as the spike set it.
    towards: [f32; 3],
    /// Where the flight starts along the tour, in m.
    from: f32,
    /// The eye's height, and how far it looks down, in m and radians.
    height: f32,
    down: f32,
    cut_leaves: bool,
    /// Everything that costs most at once is added: see [`burden`].
    heavy: bool,
}

/// The stretch of the tour with the most trees within 30 m of it.
fn leafy(scene: &Scene) -> f32 {
    let near = |along: f32| {
        (0..8)
            .map(|step| {
                let (at, _) = scene.tour.sample(along + 10.0 * step as f32);
                scene.trees.iter().filter(|t| (t[0] - at[0]).hypot(t[1] - at[1]) < 30.0).count()
            })
            .sum::<usize>()
    };
    let steps = (scene.tour.length() / 20.0) as u32;
    (0..steps).map(|i| 20.0 * i as f32).max_by_key(|&along| near(along)).unwrap_or(0.0)
}

fn views(scene: &Scene) -> [View; 6] {
    let day = [-0.45, 0.82, 0.35];
    let (low, moon) = ([-0.97, 0.13, -0.16], [-0.80, 0.36, -0.28]);
    let start = 0.3 * scene.tour.length();
    let street = |name, hour, towards| View {
        name,
        hour,
        towards,
        from: start,
        height: 3.0,
        down: -0.03,
        cut_leaves: false,
        heavy: false,
    };
    [
        street("day", 13.0, day),
        street("sunset", 17.3, low),
        street("night", 23.0, moon),
        View { from: leafy(scene), cut_leaves: true, ..street("trees", 10.0, day) },
        // The most lamps in sight at once: high up at night.
        View { height: 45.0, down: 0.3, ..street("roofs_night", 23.0, moon) },
        View { from: leafy(scene), cut_leaves: true, heavy: true, ..street("heavy_night", 23.0, moon) },
    ]
}

/// Glass panes along both sides of the flight and lamps crowded over it, as a busy shopping
/// street has: more lamps reach each place than a cell holds.
fn burden(scene: &Scene, from: f32) -> (Vec<Instance>, Vec<Lamp>) {
    let beside = |along: f32, away: f32| {
        let (at, ahead) = scene.tour.sample(along);
        let (dx, dz) = (ahead[0] - at[0], ahead[1] - at[1]);
        let long = dx.hypot(dz).max(1e-3);
        let (dx, dz) = (dx / long, dz / long);
        ([at[0] - dz * away, at[1] + dx * away], (-dz).atan2(dx))
    };
    let glass = Material { colour: [0.5, 0.62, 0.68], roughness: 0.05, opacity: 0.25, ..Material::default() };
    let panes = (0..80).map(|k| {
        let ([x, z], turn) = beside(from + 5.0 * (k / 2) as f32, if k % 2 == 0 { 5.0 } else { -5.0 });
        let mut pane = Instance::new(scene.cube, [x, 1.4, z].map(f64::from));
        pane.rotation = Quat::from_rotation_y(turn);
        pane.previous_rotation = pane.rotation;
        pane.scale = Vec3::new(3.5, 2.6, 0.06);
        pane.material = glass;
        pane
    });
    let lamps = (0..400).map(|k| {
        let away = (3.0 + 2.0 * (k % 3) as f32) * if k % 2 == 0 { 1.0 } else { -1.0 };
        let ([x, z], _) = beside(from + 0.5 * k as f32, away);
        let colour = [[1.0, 0.6, 0.25], [0.4, 0.7, 1.0], [1.0, 0.3, 0.6]][k % 3];
        let position = [x, 2.5 + 0.5 * (k % 4) as f32, z].map(f64::from);
        Lamp { position, colour, strength: 8.0, reach: 12.0, ..Lamp::default() }
    });
    (panes.collect(), lamps.collect())
}

fn camera_of(scene: &Scene, view: &View, frame: u32) -> Camera {
    let from = view.from + SPEED * frame as f32 / 60.0;
    let (a, _) = scene.tour.sample(from);
    let (b, _) = scene.tour.sample(from + 25.0);
    let yaw = (b[1] - a[1]).atan2(b[0] - a[0]);
    let (sin, cos) = view.down.sin_cos();
    let eye = [a[0], view.height, a[1]].map(f64::from);
    let ahead = [yaw.cos() * cos, -sin, yaw.sin() * cos];
    Camera::looking_at(eye, std::array::from_fn(|i| eye[i] + f64::from(ahead[i])), FOV)
}

fn picture_of(scene: &Scene, view: &View) -> Picture {
    let (mut sun, night) = daylight(view.hour);
    sun.towards = view.towards;
    let crowns = if view.cut_leaves { &scene.cut_crowns } else { &scene.solid_crowns };
    let movers = scene.movers.iter().map(|(_, instance)| *instance);
    let mut instances: Vec<Instance> =
        movers.chain(crowns.iter().copied()).chain(scene.still.iter().copied()).collect();
    let mut lamps = if night > 0.0 { scene.lamps.clone() } else { Vec::new() };
    if view.heavy {
        let (panes, crowd) = burden(scene, view.from);
        instances.extend(panes);
        lamps.extend(crowd);
    }
    Picture {
        ids: (1..=instances.len() as u64).collect(),
        colours: vec![[0.5; 3]; instances.len()],
        instances,
        sun,
        lamps,
        sky: Sky { night, ..Sky::default() },
        ..Picture::default()
    }
}

/// Puts the cars and people where they are at `frame`: they lead the picture's instances.
fn drive(scene: &Scene, picture: &mut Picture, frame: u32) {
    for ((route, _), instance) in scene.movers.iter().zip(&mut picture.instances) {
        let place = |frame: f32| {
            let (at, way) = route.sample(route.offset + route.speed * frame / 60.0);
            let half = instance.scale.y / 2.0;
            ([at[0], half, at[1]].map(f64::from), Quat::from_rotation_y(way[0].atan2(way[1])))
        };
        let (before, now) = (place(frame as f32 - 1.0), place(frame as f32));
        (instance.previous_position, instance.previous_rotation) = before;
        (instance.position, instance.rotation) = now;
    }
}

/// The middle value and the one that 99 in 100 are no greater than.
fn spread(values: &mut [f64]) -> (f64, f64) {
    values.sort_by(f64::total_cmp);
    match values.len() {
        0 => (0.0, 0.0),
        count => (values[count / 2], values[(count - 1) * 99 / 100]),
    }
}

#[test]
#[ignore = "a speed measurement: `cargo xtask bench frame` runs it"]
fn frame_speed() -> Result<()> {
    let debug = std::env::var_os("VALKYRIE_BENCH_DEBUG").is_some();
    let shots = std::env::var_os("VALKYRIE_BENCH_SHOTS").map(PathBuf::from);
    let (settle, frames) = if debug { (4, 8) } else { (SETTLE, FRAMES) };
    let mut card = Offscreen(Drawer::open(&Settings { debug, ..Settings::default() })?);
    let scene = load(&mut card.0)?;
    let mut most_memory = 0;
    println!();
    // "default" works at 1080p and shows 1440p; "native" works at 1440p. Both smooth over
    // frames.
    for (setting, scale) in [("default", 0.75), ("native", 1.0)] {
        for view in views(&scene) {
            let mut picture = picture_of(&scene, &view);
            card.0.forget();
            card.0.scale = Some(scale);
            let (mut gpu, mut cpu, mut intervals) = (Vec::new(), Vec::new(), Vec::new());
            let mut passes: BTreeMap<String, Vec<f64>> = BTreeMap::new();
            let mut last = Instant::now();
            for frame in 0..settle + frames {
                drive(&scene, &mut picture, frame);
                let camera = camera_of(&scene, &view, frame);
                card.0.gpu.begin_frame()?;
                let started = Instant::now();
                let drawn = card.0.record(&picture, &camera, SIZE, Look::Lit);
                let recorded = started.elapsed().as_secs_f64() * 1e3;
                card.0.gpu.end_frame()?;
                drawn?;
                let now = Instant::now();
                let interval = (now - last).as_secs_f64() * 1e3;
                last = now;
                if frame < settle {
                    continue;
                }
                intervals.push(interval);
                cpu.push(recorded);
                let mut of_frame: BTreeMap<&str, f64> = BTreeMap::new();
                for pass in card.0.gpu.pass_times() {
                    // The steps of one job, such as the depth pyramid's, count as one pass.
                    let job = pass.name.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ');
                    *of_frame.entry(job).or_default() += pass.milliseconds;
                }
                gpu.push(of_frame.values().sum());
                for (name, milliseconds) in of_frame {
                    passes.entry(name.replace(' ', "_")).or_default().push(milliseconds);
                }
                most_memory = most_memory.max(card.0.gpu.memory().used_by_process);
            }
            if let Some(folder) = &shots {
                let frame = settle + frames;
                drive(&scene, &mut picture, frame);
                let taken = card.capture_next(&picture, &camera_of(&scene, &view, frame), SIZE, Look::Lit)?;
                let path = folder.join(format!("{}_{setting}.png", view.name));
                std::fs::write(&path, taken.image.to_png()).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            }
            let name = format!("{}.{setting}", view.name);
            for (what, values) in [("gpu", &mut gpu), ("frame", &mut intervals), ("record", &mut cpu)] {
                let (median, worst) = spread(values);
                println!("BENCH {name}.{what} ms {median:.3}");
                println!("BENCH {name}.{what}_p99 ms {worst:.3}");
            }
            for (pass, values) in &mut passes {
                println!("BENCH {name}.pass.{pass} ms {:.3}", spread(values).0);
            }
        }
    }
    println!("BENCH memory.used MB {}", most_memory >> 20);
    let said = card.0.messages()?;
    assert!(said.is_empty(), "the debug layer said: {said:#?}");
    Ok(())
}
