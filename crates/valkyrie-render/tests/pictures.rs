//! Pictures without a window, on the card of this PC.
#![cfg(windows)]

use valkyrie_core::Quat;
use valkyrie_render::{
    Blender, Camera, Capture, Lamp, Look, Material, Offscreen, Shape, Snapshot, Sun, TextureKind, Thing,
};

const SIZE: [u32; 2] = [256, 128];

fn open() -> Offscreen {
    Offscreen::open(&valkyrie_gpu::Settings { debug: true, ..Default::default() }).expect("a card")
}

fn thing(id: u64, position: [f64; 3], scale: f32, colour: [f32; 3]) -> Thing {
    let scale = valkyrie_core::Vec3::splat(scale);
    Thing { id, shape: Shape::Box, position, rotation: Quat::IDENTITY, scale, colour, ..Thing::default() }
}

/// A red floor with its top at y 0, and a green 2 m box standing on it, seen from the south.
fn scene() -> Vec<Thing> {
    let mut floor = thing(1, [0.0, -0.5, 0.0], 1.0, [0.8, 0.1, 0.1]);
    floor.scale = valkyrie_core::Vec3::new(40.0, 1.0, 40.0);
    vec![floor, thing(2, [0.0, 1.0, 0.0], 2.0, [0.1, 0.8, 0.1])]
}

fn capture(offscreen: &mut Offscreen, things: Vec<Thing>, look: Look) -> Capture {
    let snapshot = Snapshot { things, ..Snapshot::default() };
    let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
    let camera = Camera::looking_at([0.0, 3.0, 8.0], [0.0, 1.0, 0.0], 60.0);
    offscreen.capture(&picture, &camera, SIZE, look).expect("a picture")
}

fn pixel(capture: &Capture, x: u32, y: u32) -> [u8; 3] {
    let [r, g, b, _] = capture.image.at(x, y).expect("inside");
    [r, g, b]
}

#[test]
fn every_look_shows_what_it_says() {
    let mut offscreen = open();
    let lit = capture(&mut offscreen, scene(), Look::Lit);
    assert_eq!((lit.image.width, lit.image.height, lit.ids.len()), (256, 128, 256 * 128));
    // The box in the middle, green; the floor in front of it, red; the sky at the top, blue.
    let (middle, ahead, top) = (pixel(&lit, 128, 64), pixel(&lit, 128, 120), pixel(&lit, 128, 1));
    assert!(middle[1] > 2 * middle[0].max(middle[2]), "{middle:?}");
    assert!(ahead[0] > 2 * ahead[1].max(ahead[2]), "{ahead:?}");
    assert!(top[2] > top[1] && top[1] > top[0], "{top:?}");
    // What is where, and how far: the box's near face is about 7.3 m along the view.
    assert_eq!(lit.at(128, 64).map(|a| a.0), Some(1));
    assert_eq!(lit.at(128, 120).map(|a| a.0), Some(0));
    assert_eq!(lit.at(128, 1), None);
    let distance = lit.at(128, 64).unwrap().1;
    assert!((distance - 7.2).abs() < 0.4, "{distance}");

    let normals = capture(&mut offscreen, scene(), Look::Normal);
    // The floor faces up, the box's near face south.
    assert_eq!(pixel(&normals, 128, 120), [128, 255, 128]);
    assert_eq!(pixel(&normals, 128, 64), [128, 128, 255]);

    let depth = capture(&mut offscreen, scene(), Look::Depth);
    assert!(pixel(&depth, 128, 120)[0] > pixel(&depth, 128, 64)[0]);
    assert_eq!(pixel(&depth, 128, 1), [0, 0, 0]);

    let wires = capture(&mut offscreen, scene(), Look::Wireframe);
    let dark = |c: &Capture| c.image.pixels.chunks(4).filter(|p| p[0] == 13 && p[1] == 13).count();
    assert!(dark(&wires) > 100 && dark(&wires) < 256 * 128 / 10, "{}", dark(&wires));
    assert_eq!(dark(&lit), 0);
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn a_thing_keeps_its_object_colour_and_the_same_picture_comes_out_twice() {
    let mut offscreen = open();
    let first = capture(&mut offscreen, scene(), Look::Object);
    let (floor, cube) = (pixel(&first, 128, 120), pixel(&first, 128, 64));
    assert_ne!(floor, cube);
    // Another thing before it in the list does not change its colour.
    let mut more = vec![thing(0, [30.0, 1.0, 0.0], 1.0, [1.0; 3])];
    more.extend(scene());
    let again = capture(&mut offscreen, more, Look::Object);
    assert_eq!((pixel(&again, 128, 120), pixel(&again, 128, 64)), (floor, cube));
    assert_eq!(capture(&mut offscreen, scene(), Look::Object).image, first.image);
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn a_size_of_nothing_is_refused_and_the_next_picture_comes() {
    let mut offscreen = open();
    let picture = Default::default();
    let camera = Camera::looking_at([0.0, 3.0, 8.0], [0.0; 3], 60.0);
    for size in [[0, 10], [10, 0], [9000, 10]] {
        let error = offscreen.capture(&picture, &camera, size, Look::Lit).unwrap_err();
        assert_eq!(error.code(), "render.bad_size");
    }
    let sky = offscreen.capture(&picture, &camera, [1, 1], Look::Lit).unwrap();
    assert_eq!(sky.ids, [0]);
    assert!(offscreen.messages().unwrap().is_empty());
}

fn capture_from(offscreen: &mut Offscreen, things: Vec<Thing>, eye: [f64; 3], at: [f64; 3]) -> Capture {
    let snapshot = Snapshot { things, ..Snapshot::default() };
    let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
    let camera = Camera::looking_at(eye, at, 60.0);
    offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture")
}

/// The reds of the pixels that show the floor.
fn floor_reds(capture: &Capture, rows: std::ops::Range<u32>) -> Vec<u8> {
    let pixels = rows.flat_map(|y| (0..SIZE[0]).map(move |x| (x, y)));
    pixels.filter(|&(x, y)| capture.at(x, y).is_some()).map(|(x, y)| pixel(capture, x, y)[0]).collect()
}

/// A white floor made of `material`.
fn floor_of(material: Material) -> Vec<Thing> {
    let mut floor = thing(1, [0.0, -0.5, 0.0], 1.0, [1.0; 3]);
    floor.scale = valkyrie_core::Vec3::new(200.0, 1.0, 200.0);
    floor.material = material;
    vec![floor]
}

#[test]
fn a_texture_is_laid_on_the_faces_and_blends_far_away() {
    let mut offscreen = open();
    // Black and white squares, 4 by 4 to the repeat, a repeat every 4 m.
    let checker: Vec<u8> = (0..64 * 64u32)
        .flat_map(|i| {
            let v = if (i % 64 / 16 + i / 64 / 16) % 2 == 0 { 255 } else { 0 };
            [v, v, v, 255]
        })
        .collect();
    let map = offscreen.add_texture(TextureKind::Colour, 64, 64, &checker).unwrap();
    let tiles = Material { colour_map: Some(map), tile: 4.0, ..Material::default() };

    let near = capture_from(&mut offscreen, floor_of(tiles), [0.0, 3.0, 2.0], [0.0, 0.0, 0.0]);
    let reds = floor_reds(&near, 0..SIZE[1]);
    let (dark, bright) = (reds.iter().filter(|&&r| r < 40).count(), reds.iter().filter(|&&r| r > 180).count());
    assert!(dark > reds.len() / 5 && bright > reds.len() / 5, "{dark} {bright} of {}", reds.len());

    // Towards the horizon many squares fall in one pixel: the smaller sizes even them out.
    let far = capture_from(&mut offscreen, floor_of(tiles), [0.0, 3.0, 0.0], [0.0, 2.0, -20.0]);
    let row = (SIZE[1] / 2..SIZE[1]).find(|&y| far.at(128, y).is_some_and(|a| a.1 < 90.0)).expect("floor");
    let reds = floor_reds(&far, row..row + 2);
    let (low, high) = (reds.iter().min().copied().unwrap(), reds.iter().max().copied().unwrap());
    assert!(high - low < 60 && low > 60, "{low} to {high}");
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn glow_shines_in_shade_unlit_shows_its_colour_and_things_vary() {
    let mut offscreen = open();
    let lamp = Material { glow: [2.0, 0.0, 0.0], ..Material::default() };
    let sign = Material { unlit: true, ..Material::default() };
    let mut things = vec![thing(1, [-3.0, 1.0, 0.0], 2.0, [0.0; 3]), thing(2, [0.0, 1.0, 0.0], 2.0, [0.5, 0.25, 1.0])];
    (things[0].material, things[1].material) = (lamp, sign);
    let picture = capture_from(&mut offscreen, things, [0.0, 1.0, 8.0], [0.0, 1.0, 0.0]);
    // The sun glints off it a little; its own light is red.
    let lamp = pixel(&picture, 64, 64);
    assert!(lamp[0] == 255 && lamp[1] < 40 && lamp[2] < 40, "{lamp:?}");
    // Linear 0.5, 0.25 and 1 as screens show them.
    let sign = pixel(&picture, 128, 64);
    assert!(sign.iter().zip([188u8, 137, 255]).all(|(&a, b)| a.abs_diff(b) <= 2), "{sign:?}");

    let vary = Material { vary: 0.8, ..Material::default() };
    let row = (1..6u32).map(|i| {
        let mut one = thing(u64::from(i), [f64::from(i) * 2.2 - 6.6, 1.0, 0.0], 2.0, [0.4; 3]);
        one.material = vary;
        one
    });
    let picture = capture_from(&mut offscreen, row.collect(), [0.0, 1.0, 9.0], [0.0, 1.0, 0.0]);
    let mut seen: Vec<u8> =
        (0..SIZE[0]).filter(|&x| picture.at(x, 64).is_some()).map(|x| pixel(&picture, x, 64)[0]).collect();
    seen.sort_unstable();
    seen.dedup();
    assert!(seen.len() >= 4 && seen.last().unwrap() - seen[0] > 20, "{seen:?}");
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn a_normal_map_turns_the_light_and_a_wrong_material_is_refused() {
    let mut offscreen = open();
    let flat = capture_from(&mut offscreen, floor_of(Material::default()), [0.0, 3.0, 2.0], [0.0, 0.0, 0.0]);
    // Every texel leans far to the west, away from the sun, which stands towards the east.
    let map = offscreen.add_texture(TextureKind::Normal, 1, 1, &[38, 128, 165, 255]).unwrap();
    let ridged = Material { normal_map: Some(map), tile: 1.0, ..Material::default() };
    let leaning = capture_from(&mut offscreen, floor_of(ridged), [0.0, 3.0, 2.0], [0.0, 0.0, 0.0]);
    let (a, b) = (pixel(&flat, 128, 64)[0], pixel(&leaning, 128, 64)[0]);
    assert!(a > b + 60, "{a} {b}");

    let wrong = Material { roughness: 3.0, ..Material::default() };
    let snapshot = Snapshot { things: floor_of(wrong), ..Snapshot::default() };
    let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
    let camera = Camera::looking_at([0.0, 3.0, 2.0], [0.0; 3], 60.0);
    let refused = offscreen.capture(&picture, &camera, SIZE, Look::Lit).unwrap_err();
    assert_eq!(refused.code(), "render.bad_material");
    assert!(offscreen.messages().unwrap().is_empty());
}

/// A wide white floor, seen from high in the south, under `sun` and `lamps` with `things` on it.
fn lit_floor(offscreen: &mut Offscreen, things: Vec<Thing>, sun: Sun, lamps: Vec<Lamp>) -> Capture {
    let mut all = floor_of(Material::default());
    all.extend(things);
    let snapshot = Snapshot { things: all, sun, lamps, ..Snapshot::default() };
    let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
    let camera = Camera::looking_at([0.0, 14.0, 0.01], [0.0, 0.0, 0.0], 60.0);
    offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture")
}

/// The red of the floor at a place on it, in m from the middle of the picture.
fn floor_at(capture: &Capture, x: f32, z: f32) -> u8 {
    // From 14 m up, 60 degrees across 256 pixels: 15.8 pixels to the metre.
    let pixels = 256.0 / (2.0 * 14.0 * 30.0_f32.to_radians().tan());
    pixel(capture, (128.0 + x * pixels) as u32, (64.0 + z * pixels) as u32)[0]
}

fn block(position: [f64; 3], size: [f32; 3]) -> Thing {
    let mut one = thing(7, position, 1.0, [0.8; 3]);
    one.scale = valkyrie_core::Vec3::from_array(size);
    one
}

#[test]
fn the_sun_casts_shadows_that_soften_with_distance() {
    let mut offscreen = open();
    // The sun stands 45 degrees high in the east, wide, so that its edges are soft.
    let sun = Sun { towards: [1.0, 1.0, 0.0], softness: 0.15, ..Sun::default() };
    let wall = block([1.0, 1.5, 0.0], [0.5, 3.0, 4.0]);
    let picture = lit_floor(&mut offscreen, vec![wall], sun, Vec::new());
    // The wall throws its shadow 3 m to the west; east of it the floor is in the sun.
    let (shaded, sunny) = (floor_at(&picture, -1.0, 0.0), floor_at(&picture, 3.0, 0.0));
    assert!(sunny > shaded + 80, "{shaded} {sunny}");
    // Where the shadow ends, far from what casts it, there are in-between values.
    let edge: Vec<u8> = (0..16).map(|i| floor_at(&picture, -2.2 - i as f32 * 0.1, 0.0)).collect();
    let between = edge.iter().filter(|&&v| v > shaded + 20 && v < sunny - 20).count();
    assert!(between >= 3, "{shaded} {sunny} {edge:?}");
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn a_lamp_lights_what_it_sees_and_its_own_glow_is_not_in_the_way() {
    let mut offscreen = open();
    let night = Sun { colour: [0.0; 3], ..Sun::default() };
    let lamp = Lamp { position: [0.0, 1.5, 0.0], colour: [1.0; 3], strength: 4.0, reach: 8.0, size: 0.1 };
    // A bulb that glows where the lamp is, and a wall to the east of it.
    let mut bulb = thing(8, [0.0, 1.5, 0.0], 0.4, [0.0; 3]);
    bulb.shape = Shape::Ball;
    bulb.material = Material { glow: [1.0; 3], ..Material::default() };
    let wall = block([2.0, 1.0, 0.0], [0.3, 2.0, 4.0]);
    let picture = lit_floor(&mut offscreen, vec![bulb, wall], night, vec![lamp]);
    let (west, behind, far) =
        (floor_at(&picture, -3.0, 0.0), floor_at(&picture, 3.0, 0.0), floor_at(&picture, -7.6, 0.0));
    assert!(west > behind + 30, "lit {west}, behind the wall {behind}");
    // Past its reach only the light from all round is left, as behind the wall.
    assert!(west > far + 30 && far.abs_diff(behind) < 12, "{west} {behind} {far}");
    assert!(offscreen.messages().unwrap().is_empty());
}
