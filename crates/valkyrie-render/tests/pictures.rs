//! Pictures without a window, on the card of this PC.
#![cfg(windows)]

use valkyrie_core::{DecalShape, Quat};
use valkyrie_render::{
    Blender, Camera, Capture, Decal, Grade, Lamp, Lens, Line, Look, Material, Note, Offscreen, Shape, Snapshot, Sun,
    TextureKind, Thing,
};

const SIZE: [u32; 2] = [256, 128];

/// A lens that leaves the light as it is, so that a pixel says what the surface is like.
const PLAIN: Lens = Lens { exposure: Some(1.0), motion_blur: 0.0, bloom: 0.0, focus: 0.0, defocus: 0.0 };

fn seen() -> Snapshot {
    Snapshot { lens: PLAIN, ..Snapshot::default() }
}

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
    let snapshot = Snapshot { things, ..seen() };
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
    let snapshot = Snapshot { things, ..seen() };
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
    let snapshot = Snapshot { things: floor_of(wrong), ..seen() };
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
    let snapshot = Snapshot { things: all, sun, lamps, ..seen() };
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
    let lamp =
        Lamp { position: [0.0, 1.5, 0.0], colour: [1.0; 3], strength: 4.0, reach: 8.0, size: 0.1, ..Lamp::default() };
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

#[test]
fn a_cone_lamp_lights_only_where_it_points() {
    let mut offscreen = open();
    let night = Sun { colour: [0.0; 3], ..Sun::default() };
    let torch = Lamp {
        position: [0.0, 3.0, 0.0],
        colour: [1.0; 3],
        strength: 6.0,
        reach: 20.0,
        size: 0.05,
        aim: [0.0, -1.0, 0.0],
        cone: 60.0,
        soft: 0.0,
    };
    let dark = lit_floor(&mut offscreen, Vec::new(), night, Vec::new());
    // Straight down from 3 m: a round patch 1.7 m across the middle.
    let down = lit_floor(&mut offscreen, Vec::new(), night, vec![torch]);
    assert!(floor_at(&down, 0.0, 0.0) > floor_at(&dark, 0.0, 0.0) + 60);
    for x in [-4.0, 4.0] {
        assert!(floor_at(&down, x, 0.0).abs_diff(floor_at(&dark, x, 0.0)) < 12, "lit at {x} m");
    }
    // Turned to the east, it leaves the west dark.
    let east = lit_floor(&mut offscreen, Vec::new(), night, vec![Lamp { aim: [1.0, -1.0, 0.0], ..torch }]);
    let (ahead, behind) = (floor_at(&east, 3.0, 0.0), floor_at(&east, -3.0, 0.0));
    assert!(ahead > behind + 40, "ahead {ahead}, behind {behind}");
    // A soft cone fades: more values between lit and dark along a line out of the patch.
    let between = |picture: &Capture| {
        let (lit, unlit) = (floor_at(picture, 0.0, 0.0), floor_at(&dark, 0.0, 0.0));
        (0..20).map(|i| floor_at(picture, i as f32 * 0.12, 0.0)).filter(|&v| v > unlit + 15 && v + 25 < lit).count()
    };
    let soft = lit_floor(&mut offscreen, Vec::new(), night, vec![Lamp { soft: 1.0, ..torch }]);
    assert!(between(&soft) >= between(&down) + 3, "soft {}, hard {}", between(&soft), between(&down));
    assert!(offscreen.messages().unwrap().is_empty());
}

/// The colour of the floor at a place on it, in m from the middle of a `lit_floor` picture.
fn colour_at(capture: &Capture, x: f32, z: f32) -> [u8; 3] {
    let pixels = 256.0 / (2.0 * 14.0 * 30.0_f32.to_radians().tan());
    pixel(capture, (128.0 + x * pixels) as u32, (64.0 + z * pixels) as u32)
}

#[test]
fn light_bounces_off_what_the_sun_hits_and_not_into_the_shut_in() {
    let mut offscreen = open();
    // The sun low in the west on a red wall that faces it, east of the middle.
    let sun = Sun { towards: [-1.0, 1.0, 0.0], ..Sun::default() };
    let mut wall = block([1.0, 1.5, 0.0], [0.5, 3.0, 4.0]);
    wall.colour = [1.0, 0.05, 0.05];
    let picture = lit_floor(&mut offscreen, vec![wall], sun, Vec::new());
    let (near, far) = (colour_at(&picture, 0.3, 0.0), colour_at(&picture, -5.0, 0.0));
    let redness = |c: [u8; 3]| i32::from(c[0]) - i32::from(c[1]);
    assert!(redness(near) > redness(far) + 12, "near the wall {near:?}, away from it {far:?}");

    // Under a wide low roof less of the sky reaches the floor.
    let night = Sun { colour: [0.0; 3], ..Sun::default() };
    let roof = block([4.0, 1.0, 0.0], [5.0, 0.2, 8.0]);
    let mut capture = lit_floor(&mut offscreen, vec![roof], night, Vec::new());
    let open_floor = colour_at(&capture, -4.0, 0.0);
    // Seen from a low eye, under the roof's edge.
    let mut things = floor_of(Material::default());
    things.push(block([4.0, 1.0, 0.0], [5.0, 0.2, 8.0]));
    let snapshot = Snapshot { things, sun: night, ..seen() };
    let drawn = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
    let camera = Camera::looking_at([-2.0, 0.5, 0.0], [4.0, 0.0, 0.0], 60.0);
    capture = offscreen.capture(&drawn, &camera, SIZE, Look::Lit).expect("a picture");
    let under = pixel(&capture, 128, 70);
    assert!(u32::from(under[2]) * 2 < u32::from(open_floor[2]), "under the roof {under:?}, open {open_floor:?}");
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn a_mirror_shows_what_stands_on_it() {
    let mut offscreen = open();
    let mirror = Material { roughness: 0.02, metal: 1.0, ..Material::default() };
    let mut things = floor_of(mirror);
    let mut green = block([0.0, 1.0, -2.0], [2.0, 2.0, 1.0]);
    green.colour = [0.05, 0.8, 0.05];
    things.push(green);
    let snapshot = Snapshot { things, ..seen() };
    let drawn = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
    let camera = Camera::looking_at([0.0, 2.0, 4.0], [0.0, 0.0, -0.5], 60.0);
    let capture = offscreen.capture(&drawn, &camera, SIZE, Look::Lit).expect("a picture");
    // The floor in front of the box shows the box; beside it, the sky.
    let (before, beside) = (pixel(&capture, 128, 70), pixel(&capture, 20, 70));
    assert!(before[1] > before[2].saturating_add(40), "{before:?}");
    assert!(beside[2] >= beside[1], "{beside:?}");
    assert!(offscreen.messages().unwrap().is_empty());
}

/// How near two pictures are, in dB; higher is nearer.
fn likeness(one: &Capture, other: &Capture) -> f64 {
    let (one_pixels, other_pixels) = (one.image.pixels.as_chunks::<4>().0, other.image.pixels.as_chunks::<4>().0);
    let pairs = one_pixels.iter().zip(other_pixels);
    let squared: f64 = pairs.flat_map(|(a, b)| (0..3).map(move |i| f64::from(a[i].abs_diff(b[i])).powi(2))).sum();
    let mean = squared / (one.image.pixels.len() / 4 * 3) as f64;
    10.0 * (255.0 * 255.0 / mean.max(1e-9)).log10()
}

#[test]
fn the_picture_is_close_to_the_one_worked_out_the_slow_way() {
    let mut offscreen = open();
    let red = |mut t: Thing| {
        t.colour = [0.8, 0.1, 0.1];
        t
    };
    let glossy = Material { roughness: 0.15, metal: 1.0, ..Material::default() };
    let mut mirror = block([-2.5, 0.8, -1.0], [1.5, 1.6, 0.3]);
    mirror.material = glossy;
    let mut things = floor_of(Material::default());
    things.extend([red(block([1.5, 1.2, -1.0], [0.4, 2.4, 3.0])), block([0.0, 2.2, -2.0], [5.0, 0.2, 2.0]), mirror]);
    let lamps = vec![
        Lamp {
            position: [-0.5, 1.6, -1.5],
            colour: [1.0, 0.8, 0.5],
            strength: 3.0,
            reach: 10.0,
            size: 0.2,
            ..Lamp::default()
        },
        Lamp {
            position: [3.0, 1.0, 1.0],
            colour: [0.4, 0.6, 1.0],
            strength: 2.0,
            reach: 8.0,
            size: 0.1,
            ..Lamp::default()
        },
    ];
    let camera = Camera::looking_at([0.0, 4.0, 6.0], [0.0, 0.5, -1.0], 60.0);
    // By day and by night.
    for hour in [15.0, 22.0] {
        let (sun, night) = valkyrie_render::daylight(hour);
        let sky = valkyrie_render::Sky { night, ..Default::default() };
        let snapshot = Snapshot { things: things.clone(), lamps: lamps.clone(), sun, sky, ..seen() };
        let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
        let truth = offscreen.capture_reference(&picture, &camera, SIZE).expect("a reference");
        let fast = offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture");
        let near = likeness(&truth, &fast);
        println!("hour {hour}: {near:.2} dB");
        if let Ok(folder) = std::env::var("VALKYRIE_PICTURE_DUMP") {
            std::fs::write(format!("{folder}/truth-{hour}.png"), truth.image.to_png()).unwrap();
            std::fs::write(format!("{folder}/fast-{hour}.png"), fast.image.to_png()).unwrap();
            let mut difference = truth.image.clone();
            let found = fast.image.pixels.as_chunks::<4>().0;
            for (d, f) in difference.pixels.as_chunks_mut::<4>().0.iter_mut().zip(found) {
                (0..3).for_each(|i| d[i] = d[i].abs_diff(f[i]).saturating_mul(8));
            }
            std::fs::write(format!("{folder}/diff-{hour}.png"), difference.to_png()).unwrap();
        }
        // Spike 5's bar: 36.5 dB against its reference with bounce light.
        assert!(near >= 36.5, "at hour {hour} only {near:.2} dB");
    }
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn water_foams_where_it_is_shallow() {
    let mut offscreen = open();
    let water = Material { waves: 0.05, ..Material::default() };
    let mut sea = block([0.0, -0.5, 0.0], [30.0, 1.0, 30.0]);
    (sea.colour, sea.material) = ([0.0, 0.05, 0.08], water);
    // A bank that comes to 10 cm under the surface, east of the middle.
    let bank = block([5.0, -0.6, 0.0], [6.0, 1.0, 6.0]);
    let snapshot = Snapshot { things: vec![sea, bank], ..seen() };
    let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
    let camera = Camera::looking_at([0.0, 14.0, 0.01], [0.0, 0.0, 0.0], 60.0);
    let capture = offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture");
    // How bright the water is over the bank and over the deep, over a patch of each.
    let patch = |x: f32| {
        (0..100)
            .map(|i| u32::from(colour_at(&capture, x + (i % 10) as f32 * 0.2, (i / 10) as f32 * 0.2 - 1.0)[0]))
            .sum::<u32>()
            / 100
    };
    let (shallow, deep) = (patch(3.5), patch(-6.0));
    assert!(shallow > deep + 40, "shallow {shallow}, deep {deep}");
    assert!(offscreen.messages().unwrap().is_empty());
}

/// How bright the whole picture is, 0 to 255.
fn brightness(capture: &Capture) -> u32 {
    let pixels = capture.image.pixels.as_chunks::<4>().0;
    let total: u64 = pixels.iter().map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])).sum();
    (total / (pixels.len() as u64 * 3)) as u32
}

fn through(offscreen: &mut Offscreen, snapshot: &Snapshot) -> Capture {
    let picture = Blender::default().picture(offscreen.shapes(), snapshot, snapshot, 1.0);
    let camera = Camera::looking_at([0.0, 4.0, 6.0], [0.0, 0.5, -1.0], 60.0);
    offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture")
}

#[test]
fn the_eye_settles_on_how_bright_the_place_is() {
    let mut offscreen = open();
    let with = |hour: f32, exposure| {
        let (sun, night) = valkyrie_render::daylight(hour);
        let sky = valkyrie_render::Sky { night, ..Default::default() };
        let lens = Lens { exposure, ..PLAIN };
        Snapshot { things: floor_of(Material::default()), sun, sky, lens, ..Snapshot::default() }
    };
    let mut at = |hour, exposure| brightness(&through(&mut offscreen, &with(hour, exposure)));
    let (noon, night) = (at(12.0, Some(1.0)), at(23.0, Some(1.0)));
    let (noon_seen, night_seen) = (at(12.0, None), at(23.0, None));
    // Glare is taken down and the night is brought up, though it stays night.
    assert!(noon_seen + 10 < noon, "noon {noon} seen as {noon_seen}");
    assert!(night_seen > night + 10, "night {night} seen as {night_seen}");
    assert!(night_seen + 40 < noon_seen, "night {night_seen}, noon {noon_seen}");
    // Nothing is left over from the picture before.
    assert_eq!(at(12.0, None), noon_seen);
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn bright_things_spill_a_glow_around_them() {
    let mut offscreen = open();
    let mut lamp = block([0.0, 1.0, -1.0], [1.0, 1.0, 1.0]);
    (lamp.colour, lamp.material) = ([0.0; 3], Material { glow: [30.0, 20.0, 10.0], ..Material::default() });
    let night = Sun { colour: [0.0; 3], ..Sun::default() };
    let mut at = |bloom| {
        let lens = Lens { bloom, ..PLAIN };
        let things = vec![lamp];
        let sky = valkyrie_render::Sky { night: 1.0, ..Default::default() };
        through(&mut offscreen, &Snapshot { things, sun: night, sky, lens, ..Snapshot::default() })
    };
    let (without, with) = (at(0.0), at(0.3));
    // Just beside the box.
    let edge = (0..SIZE[0]).find(|&x| without.ids[(SIZE[0] * 64 + x) as usize] != 0).expect("the box is seen");
    let (dark, spilled) = (pixel(&without, edge - 6, 64), pixel(&with, edge - 6, 64));
    assert!(spilled[0] > dark[0].saturating_add(30), "{dark:?} {spilled:?}");
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn a_moving_thing_smears_along_its_way_when_asked_to() {
    let mut offscreen = open();
    let mut box_of = block([0.0, 1.0, -1.0], [0.6, 1.0, 0.6]);
    (box_of.colour, box_of.material) = ([1.0, 1.0, 1.0], Material { unlit: false, ..Material::default() });
    let before = Snapshot { things: vec![box_of], tick: 0, ..seen() };
    let mut moved = box_of;
    moved.position[0] = 1.5;
    let mut at = |motion_blur| {
        let lens = Lens { motion_blur, ..PLAIN };
        let after = Snapshot { things: vec![moved], tick: 1, lens, ..Snapshot::default() };
        // The box was last drawn where it was before.
        let mut blender = Blender::default();
        blender.picture(offscreen.shapes(), &before, &before, 1.0);
        let picture = blender.picture(offscreen.shapes(), &before, &after, 1.0);
        let camera = Camera::looking_at([0.0, 1.0, 5.0], [0.0, 1.0, -1.0], 60.0);
        offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture")
    };
    let (sharp, smeared) = (at(0.0), at(1.0));
    // Where the box's left edge is now, against the sky.
    let edge = (0..SIZE[0]).find(|&x| sharp.ids[(SIZE[0] * 64 + x) as usize] != 0).expect("the box is seen");
    let apart = |c: &Capture| pixel(c, edge + 2, 64)[0].abs_diff(pixel(c, edge - 2, 64)[0]);
    assert!(apart(&sharp) > 30, "{}", apart(&sharp));
    assert!(apart(&smeared) < apart(&sharp) * 2 / 3, "{} {}", apart(&smeared), apart(&sharp));
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn thick_air_shows_a_beam_and_the_shadow_in_it() {
    let mut offscreen = open();
    // A dark, foggy night and a torch 3.5 m up that points down, seen from the side.
    let torch =
        Lamp { position: [0.0, 3.5, 0.0], strength: 30.0, size: 0.05, cone: 45.0, soft: 0.2, ..Lamp::default() };
    let lid = block([0.0, 2.4, 0.0], [1.4, 0.1, 1.4]);
    let mut air = |fog: f32, things: Vec<Thing>| {
        let sky = valkyrie_render::Sky { night: 1.0, fog, clouds: 0.0, ..Default::default() };
        let night = Sun { colour: [0.0; 3], ..Sun::default() };
        let snapshot = Snapshot { things, sun: night, sky, lamps: vec![torch], ..seen() };
        let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
        let camera = Camera::looking_at([0.0, 1.5, 10.0], [0.0, 1.5, 0.0], 60.0);
        // The same picture several times, so that the blend over frames settles.
        let mut capture = offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture");
        for _ in 0..16 {
            capture = offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture");
        }
        capture
    };
    // 22.2 pixels to the metre around the middle of the view.
    let at = |c: &Capture, x: f32, y: f32| {
        let [r, g, b] = pixel(c, (128.0 + x * 22.2) as u32, (64.0 - (y - 1.5) * 22.2) as u32);
        u32::from(r) + u32::from(g) + u32::from(b)
    };
    let clear = air(0.0002, Vec::new());
    let thick = air(0.06, Vec::new());
    assert!(
        at(&thick, 0.0, 1.8) > at(&thick, 3.5, 1.8) + 30,
        "beam {}, beside it {}",
        at(&thick, 0.0, 1.8),
        at(&thick, 3.5, 1.8)
    );
    let (in_line, aside) = (at(&clear, 0.0, 1.8), at(&clear, 3.5, 1.8));
    assert!(in_line.abs_diff(aside) < 8, "clear air shows no beam: {in_line} and {aside} beside it");
    let lidded = air(0.06, vec![lid]);
    assert!(
        at(&thick, 0.0, 1.2) > at(&lidded, 0.0, 1.2) + 30,
        "open {}, under the lid {}",
        at(&thick, 0.0, 1.2),
        at(&lidded, 0.0, 1.2)
    );
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn a_fog_volume_is_seen_where_it_is_and_takes_its_colour() {
    let mut offscreen = open();
    let torch = Lamp { position: [0.0, 4.0, 0.0], strength: 30.0, size: 0.05, colour: [1.0; 3], ..Lamp::default() };
    let mut air = |volumes: Vec<valkyrie_render::FogVolume>| {
        let sky = valkyrie_render::Sky { night: 1.0, clouds: 0.0, ..Default::default() };
        let night = Sun { colour: [0.0; 3], ..Sun::default() };
        let snapshot = Snapshot { sun: night, sky, lamps: vec![torch], fog_volumes: volumes, ..seen() };
        let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
        let camera = Camera::looking_at([0.0, 1.5, 10.0], [0.0, 1.5, 0.0], 60.0);
        let mut capture = offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture");
        for _ in 0..16 {
            capture = offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture");
        }
        capture
    };
    // 22.2 pixels to the metre around the middle of the view.
    let at = |c: &Capture, x: f32, y: f32| pixel(c, (128.0 + x * 22.2) as u32, (64.0 - (y - 1.5) * 22.2) as u32);
    let green = valkyrie_render::FogVolume {
        position: [-2.0, 1.5, 0.0],
        half: [1.2, 1.2, 1.2],
        density: 0.3,
        colour: [0.1, 1.0, 0.1],
        soft: 0.2,
        ..Default::default()
    };
    let clear = air(Vec::new());
    let banked = air(vec![green]);
    let (inside, outside) = (at(&banked, -2.0, 1.5), at(&banked, 2.0, 1.5));
    assert!(i32::from(inside[1]) > i32::from(at(&clear, -2.0, 1.5)[1]) + 25, "lit fog {inside:?}");
    assert!(i32::from(inside[1]) > i32::from(inside[0]) + 20, "green fog {inside:?}");
    let near = |a: [u8; 3], b: [u8; 3]| (0..3).all(|i| a[i].abs_diff(b[i]) < 8);
    assert!(near(outside, at(&clear, 2.0, 1.5)), "no fog outside the box: {outside:?}");
    // A ball of the same halves leaves the corner of the box clear.
    let ball = air(vec![valkyrie_render::FogVolume { round: true, ..green }]);
    let (corner, boxed) = (at(&ball, -3.0, 2.5), at(&banked, -3.0, 2.5));
    assert!(i32::from(boxed[1]) > i32::from(corner[1]) + 10, "box {boxed:?}, ball {corner:?}");
    assert!(offscreen.messages().unwrap().is_empty());
}

/// A court with thin posts, a glossy box, a lamp and the sun: what upscaling has to get right.
fn court() -> Snapshot {
    let mut things = floor_of(Material::default());
    let mut red = block([1.5, 1.2, -1.0], [0.4, 2.4, 3.0]);
    red.colour = [0.8, 0.1, 0.1];
    let mut glossy = block([-2.5, 0.8, -1.0], [1.5, 1.6, 0.3]);
    glossy.material = Material { roughness: 0.15, metal: 1.0, ..Material::default() };
    things.extend([red, block([0.0, 2.2, -2.0], [5.0, 0.2, 2.0]), glossy]);
    for i in 0..24 {
        things.push(block([f64::from(i) * 0.25 - 3.0, 0.5, 1.0], [0.04, 1.0, 0.04]));
    }
    // Each its own ID, by which the frames of a moving picture are matched.
    for (id, thing) in (1..).zip(&mut things) {
        thing.id = id;
    }
    let lamp = Lamp { position: [-0.5, 1.6, -1.5], strength: 3.0, reach: 10.0, size: 0.2, ..Lamp::default() };
    let (sun, night) = valkyrie_render::daylight(15.0);
    let sky = valkyrie_render::Sky { night, ..Default::default() };
    Snapshot { things, lamps: vec![lamp], sun, sky, ..seen() }
}

#[test]
fn an_upscaled_still_picture_is_close_to_the_one_worked_out_in_full() {
    let mut offscreen = open();
    let snapshot = court();
    let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
    let camera = Camera::looking_at([0.0, 3.0, 6.0], [0.0, 0.5, -1.0], 60.0);
    let size = [320, 180];
    let full = offscreen.capture(&picture, &camera, size, Look::Lit).expect("a picture");
    let mut at = |scale: Option<f32>| {
        offscreen.set_render_scale(scale);
        offscreen.capture(&picture, &camera, size, Look::Lit).expect("a picture")
    };
    let (smoothed, larger, small) = (at(Some(1.0)), at(Some(0.75)), at(Some(0.5)));
    assert_eq!(at(Some(0.75)).image.pixels, larger.image.pixels, "the same picture twice");
    assert_eq!(at(None).image.pixels, full.image.pixels, "and as before without it");
    let near = [&smoothed, &larger, &small].map(|c| likeness(&full, c));
    println!(
        "native, smoothed: {:.2} dB; from three quarters: {:.2} dB; from half: {:.2} dB",
        near[0], near[1], near[2]
    );
    if let Ok(folder) = std::env::var("VALKYRIE_PICTURE_DUMP") {
        for (name, capture) in [("full", &full), ("smoothed", &smoothed), ("larger", &larger), ("small", &small)] {
            std::fs::write(format!("{folder}/up-{name}.png"), capture.image.to_png()).unwrap();
        }
    }
    assert!(near[0] > 30.0 && near[1] > 28.0 && near[2] > 24.0, "{near:?}");
    assert!(near[1] > near[2], "more pixels worked out, closer: {near:?}");
    // What is where is told for every pixel shown.
    assert_eq!((larger.ids.len(), larger.distance.len()), (320 * 180, 320 * 180));
    assert_eq!(larger.at(160, 90).map(|a| a.0), full.at(160, 90).map(|a| a.0));
    assert!(offscreen.messages().unwrap().is_empty());
}

/// Frames of a court seen from a moving eye, with a box that drives past the posts; at night the
/// court has three tubes of neon.
fn passing(offscreen: &Offscreen, pan: f64, drive: f64, night: bool) -> Vec<(valkyrie_render::Picture, Camera)> {
    let mut blender = Blender::default();
    let at = |frame: u32| {
        let mut snapshot = court();
        if night {
            let (sun, night) = valkyrie_render::daylight(23.0);
            (snapshot.sun, snapshot.sky.night) = (sun, night);
            for (number, glow) in [[6.0, 0.4, 3.0], [0.4, 5.0, 6.0], [6.0, 3.0, 0.3]].into_iter().enumerate() {
                let mut tube = block([number as f64 * 1.8 - 1.8, 1.9, -0.9], [1.2, 0.06, 0.06]);
                tube.material = Material { glow, ..Material::default() };
                snapshot.things.push(Thing { id: 400 + number as u64, ..tube });
            }
        }
        let car = block([-5.0 + drive * f64::from(frame), 0.6, 2.0], [1.2, 0.8, 0.6]);
        snapshot.things.push(Thing { id: 500, colour: [0.1, 0.2, 0.9], ..car });
        snapshot.tick = u64::from(frame);
        snapshot
    };
    (0..48_u32)
        .map(|frame| {
            let picture = blender.picture(offscreen.shapes(), &at(frame.saturating_sub(1)), &at(frame), 1.0);
            let x = pan * f64::from(frame);
            (picture, Camera::looking_at([x, 3.0, 6.0], [x, 0.5, -1.0], 60.0))
        })
        .collect()
}

/// The frames a window would have shown, one after the other.
fn played(
    offscreen: &mut Offscreen,
    frames: &[(valkyrie_render::Picture, Camera)],
    size: [u32; 2],
    scale: Option<f32>,
) -> Vec<Capture> {
    offscreen.set_render_scale(scale);
    offscreen.capture(&frames[0].0, &frames[0].1, size, Look::Lit).expect("a picture");
    let seen = frames[1..]
        .iter()
        .map(|(picture, camera)| offscreen.capture_next(picture, camera, size, Look::Lit).expect("a picture"))
        .collect();
    offscreen.set_render_scale(None);
    seen
}

#[test]
fn upscaled_movement_stays_close_to_native_frame_by_frame() {
    let mut offscreen = open();
    // A slow pan along the posts, a fast turn, a thing that drives past an eye at rest, and neon.
    let runs = [
        ("slow pan", 0.01, 0.0, false, 28.0),
        ("fast pan", 0.12, 0.0, false, 26.0),
        ("car", 0.0, 0.2, false, 28.0),
        ("neon at night", 0.01, 0.2, true, 25.0),
    ];
    for (name, pan, drive, night, least) in runs {
        let frames = passing(&offscreen, pan, drive, night);
        let native = played(&mut offscreen, &frames, [320, 180], None);
        let upscaled = played(&mut offscreen, &frames, [320, 180], Some(0.75));
        let near = native.iter().zip(&upscaled).map(|(a, b)| likeness(a, b));
        let (frame, worst) = near.enumerate().min_by(|a, b| a.1.total_cmp(&b.1)).expect("frames");
        println!("{name}: worst {worst:.2} dB at frame {}", frame + 1);
        if let Ok(folder) = std::env::var("VALKYRIE_PICTURE_DUMP") {
            let name = name.replace(' ', "-");
            std::fs::write(format!("{folder}/move-{name}.png"), upscaled[frame].image.to_png()).unwrap();
            std::fs::write(format!("{folder}/move-{name}-native.png"), native[frame].image.to_png()).unwrap();
        }
        assert!(worst > least, "{name}: {worst:.2} dB at frame {}", frame + 1);
    }
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn a_thing_that_drives_takes_its_shadow_with_it() {
    let mut offscreen = open();
    // The sun stands 45 degrees high in the east, and a box drives north: its shadow lies west.
    let sun = Sun { towards: [1.0, 1.0, 0.0], softness: 0.05, ..Sun::default() };
    let at = |z: f64| {
        let mut things = floor_of(Material::default());
        things.push(Thing { id: 2, ..block([1.0, 1.0, z], [0.6, 2.0, 1.2]) });
        Snapshot { things, sun, ..seen() }
    };
    let mut blender = Blender::default();
    // 0.2 m a frame: it covers a place for six frames.
    let frames: Vec<_> = (0..24_u32)
        .map(|n| {
            let z = |n: u32| 3.0 - 0.2 * f64::from(n);
            let picture = blender.picture(offscreen.shapes(), &at(z(n.saturating_sub(1))), &at(z(n)), 1.0);
            (picture, Camera::looking_at([0.0, 9.0, 0.01], [0.0, 0.0, 0.0], 60.0))
        })
        .collect();
    let moving = played(&mut offscreen, &frames, SIZE, None);
    let (picture, camera) = &frames[15];
    let still = offscreen.capture(picture, camera, SIZE, Look::Lit).expect("a picture");
    // The middle of the shadow at frame 15, and floor in the sun.
    let z = 3.0 - 0.2 * 15.0;
    let (shaded, sunny) = (floor_at(&still, -0.2, z), floor_at(&still, -3.0, z));
    let driving = floor_at(&moving[14], -0.2, z);
    assert!(sunny > shaded + 60, "there is a shadow to see: {shaded} {sunny}");
    // Nearer the shadow at rest than a third of the way to the sunlit floor. The rest of the way
    // is light that bounced there before the box came, which is let go of over half a second.
    let third = (sunny - shaded) / 3;
    assert!(driving.abs_diff(shaded) < third, "as dark while driving: {driving}, at rest {shaded}, sunlit {sunny}");
}

#[test]
fn a_bank_that_holds_the_eye_stays_when_there_is_no_room_for_all() {
    let mut offscreen = open();
    let torch = Lamp { position: [0.0, 4.0, 0.0], strength: 30.0, size: 0.05, colour: [1.0; 3], ..Lamp::default() };
    let mut air = |volumes: Vec<valkyrie_render::FogVolume>| {
        let sky = valkyrie_render::Sky { night: 1.0, clouds: 0.0, ..Default::default() };
        let night = Sun { colour: [0.0; 3], ..Sun::default() };
        let snapshot = Snapshot { sun: night, sky, lamps: vec![torch], fog_volumes: volumes, ..seen() };
        let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
        let camera = Camera::looking_at([0.0, 1.5, 10.0], [0.0, 1.5, 0.0], 60.0);
        let capture = offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture");
        pixel(&capture, 128, 64)
    };
    // A large green bank whose middle is far off and which reaches past the eye.
    let green = valkyrie_render::FogVolume {
        position: [0.0, 1.5, -80.0],
        half: [100.0, 5.0, 100.0],
        density: 0.05,
        colour: [0.1, 1.0, 0.1],
        ..Default::default()
    };
    // Forty small puffs behind the eye, each with its middle far nearer than the bank's.
    let puffs = (0..40).map(|i| valkyrie_render::FogVolume {
        position: [f64::from(i % 8) - 4.0, 1.5, 20.0 + f64::from(i / 8)],
        half: [0.3; 3],
        density: 0.1,
        ..Default::default()
    });
    let alone = air(vec![green]);
    let mut all: Vec<_> = puffs.collect();
    all.push(green);
    let crowded = air(all);
    assert!(i32::from(alone[1]) > i32::from(alone[0]) + 20, "the bank is seen: {alone:?}");
    assert!((0..3).all(|i| alone[i].abs_diff(crowded[i]) < 8), "and stays: {alone:?} {crowded:?}");
}

#[test]
fn a_grade_changes_the_picture_as_it_is_set() {
    let mut offscreen = open();
    let mut take = |grade: Grade| {
        let snapshot = Snapshot { grade, ..court() };
        let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
        let camera = Camera::looking_at([0.0, 3.0, 6.0], [0.0, 0.5, -1.0], 60.0);
        offscreen.capture(&picture, &camera, [320, 180], Look::Lit).expect("a picture")
    };
    let plain = take(Grade::default());
    let pixels = |c: &Capture| {
        c.image.pixels.as_chunks::<4>().0.iter().map(|p| [p[0], p[1], p[2]].map(i32::from)).collect::<Vec<_>>()
    };
    let mean = |c: &Capture| {
        let all = pixels(c);
        [0, 1, 2].map(|i| all.iter().map(|p| p[i]).sum::<i32>() / all.len() as i32)
    };
    let grey = take(Grade { saturation: 0.0, ..Grade::default() });
    assert!(pixels(&grey).iter().all(|p| (p[0] - p[1]).abs() <= 1 && (p[1] - p[2]).abs() <= 1), "no colour is left");
    let warm = take(Grade { tint: [1.0, 0.7, 0.4], ..Grade::default() });
    let ([r, g, b], [wr, wg, wb]) = (mean(&plain), mean(&warm));
    assert!(wr >= r - 2 && g - wg > 8 && b - wb > g - wg, "warmer: {:?} then {:?}", mean(&plain), mean(&warm));
    let lifted = take(Grade { lift: [0.15; 3], ..Grade::default() });
    let darkest = |c: &Capture| pixels(c).iter().map(|p| p[1]).min().unwrap();
    assert!(darkest(&lifted) > darkest(&plain) + 20, "no more deep shadow");
    assert!(mean(&take(Grade { gamma: [1.8; 3], ..Grade::default() }))[1] > mean(&plain)[1] + 3);
    assert!(mean(&take(Grade { gain: [0.6; 3], ..Grade::default() }))[1] < mean(&plain)[1] - 20);
    let hard = take(Grade { contrast: 1.5, ..Grade::default() });
    let brightest = |c: &Capture| pixels(c).iter().map(|p| p[1]).max().unwrap();
    assert!(darkest(&hard) < darkest(&plain) - 5, "deeper shadows: {} {}", darkest(&hard), darkest(&plain));
    assert!(brightest(&hard) >= brightest(&plain), "and no duller highlights");
    let dim = take(Grade { vignette: 0.8, ..Grade::default() });
    let corner = |c: &Capture| pixel(c, 2, 2)[1];
    assert!(i32::from(corner(&dim)) < i32::from(corner(&plain)) - 40, "{} {}", corner(&dim), corner(&plain));
    assert!(pixel(&dim, 160, 90)[1].abs_diff(pixel(&plain, 160, 90)[1]) <= 1, "the middle stays");
    let grainy = take(Grade { grain: 1.0, ..Grade::default() });
    let rough = pixels(&grainy).iter().zip(pixels(&plain)).filter(|(a, b)| (a[1] - b[1]).abs() > 3).count();
    assert!(rough > 320 * 180 / 4, "grain all over: {rough}");
    assert_eq!(take(Grade { grain: 1.0, ..Grade::default() }).image.pixels, grainy.image.pixels, "the same grain");
    let fringed = take(Grade { fringe: 1.0, ..Grade::default() });
    let parted = |c: &Capture| {
        let both = pixels(c).into_iter().zip(pixels(&plain));
        both.filter(|(a, b)| ((a[0] - a[2]) - (b[0] - b[2])).abs() > 20).count()
    };
    assert!(parted(&fringed) > 50, "red and blue part at edges: {}", parted(&fringed));
    assert_eq!(take(Grade::default()).image.pixels, plain.image.pixels, "and back to nothing");
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn only_what_is_in_focus_stays_sharp() {
    let mut offscreen = open();
    let mut take = |lens: Lens| {
        // On the left a block 3 m ahead, on the right one 15 m ahead, each seen as large.
        let things = vec![thing(101, [-1.0, 0.0, -3.0], 0.8, [0.02; 3]), thing(102, [5.0, 0.0, -15.0], 4.0, [0.02; 3])];
        let snapshot = Snapshot { things, lens, ..seen() };
        let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
        let camera = Camera::looking_at([0.0, 0.0, 0.0], [0.0, 0.0, -1.0], 60.0);
        offscreen.capture(&picture, &camera, [320, 180], Look::Lit).expect("a picture")
    };
    // How steep the steepest step along the middle row is, over one half of the picture.
    let edge = |c: &Capture, from: u32| {
        (from..from + 159).map(|x| i32::from(pixel(c, x + 1, 90)[1]).abs_diff(pixel(c, x, 90)[1].into())).max().unwrap()
    };
    let plain = take(PLAIN);
    let near = take(Lens { focus: 3.0, defocus: 1.0, ..PLAIN });
    let far = take(Lens { focus: 15.0, defocus: 1.0, ..PLAIN });
    let (left, right) = (edge(&plain, 0), edge(&plain, 160));
    assert!(left > 40 && right > 40, "both blocks stand out: {left} {right}");
    assert!(edge(&near, 0) > left * 3 / 4, "the near block stays sharp: {} of {left}", edge(&near, 0));
    assert!(edge(&near, 160) < right / 2, "the far one does not: {} of {right}", edge(&near, 160));
    assert!(edge(&far, 160) > right * 3 / 4, "{} of {right}", edge(&far, 160));
    assert!(edge(&far, 0) < left / 2, "{} of {left}", edge(&far, 0));
    let off = take(Lens { focus: 3.0, defocus: 0.0, ..PLAIN });
    assert_eq!(off.image.pixels, plain.image.pixels);
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn wet_ground_shows_what_stands_over_it_and_a_roof_keeps_it_dry() {
    let mut offscreen = open();
    let cube = |id, at, scale: [f32; 3], material: Material| {
        let mut thing = thing(id, at, 1.0, material.colour);
        thing.scale = valkyrie_core::Vec3::from(scale);
        thing.material = material;
        thing
    };
    let grey = Material { colour: [0.2; 3], roughness: 0.9, ..Material::default() };
    let mut take = |roofed: bool, wetness: f32, puddles: f32, rain: f32, seconds: f32, wet: f32| {
        // A glowing panel 4 m in front of the eye's side of the floor.
        let mut things = vec![
            cube(1, [0.0, -0.5, 0.0], [40.0, 1.0, 40.0], Material { wet, ..grey }),
            cube(2, [0.0, 1.2, -4.0], [2.0, 0.6, 0.1], Material { glow: [6.0, 1.0, 1.0], ..grey }),
        ];
        if roofed {
            things.push(cube(3, [0.0, 3.5, 0.0], [6.0, 0.2, 3.0], grey));
        }
        let sky =
            valkyrie_render::Sky { night: 1.0, clouds: 0.0, wetness, puddles, rain, seconds, ..Default::default() };
        let sun = Sun { colour: [0.0; 3], ..Sun::default() };
        let snapshot = Snapshot { things, sky, sun, lens: PLAIN, ..Snapshot::default() };
        let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
        let camera = Camera::looking_at([0.0, 1.5, 4.0], [0.0, 0.5, -3.0], 60.0);
        offscreen.capture(&picture, &camera, [320, 180], Look::Lit).expect("a picture")
    };
    // Where the floor mirrors the panel towards the eye.
    let mirrored = |c: &Capture| i32::from(pixel(c, 160, 138)[0]);
    let dry = take(false, 0.0, 0.0, 0.0, 0.0, 0.0);
    let wet = take(false, 1.0, 0.0, 0.0, 0.0, 0.0);
    let puddled = take(false, 0.0, 1.0, 0.0, 0.0, 0.0);
    assert!(mirrored(&wet) > mirrored(&dry) + 40, "wet: {} after {}", mirrored(&wet), mirrored(&dry));
    assert!(mirrored(&puddled) > mirrored(&dry) + 40, "puddle: {}", mirrored(&puddled));
    let by_material = take(false, 0.0, 0.0, 0.0, 0.0, 1.0);
    assert!(mirrored(&by_material) > mirrored(&dry) + 40, "its own wetness: {}", mirrored(&by_material));
    let (under, under_wet) = (take(true, 0.0, 0.0, 0.0, 0.0, 0.0), take(true, 1.0, 1.0, 0.0, 0.0, 0.0));
    let change = (mirrored(&under_wet) - mirrored(&under)).abs();
    assert!(change <= 3, "under a roof the weather does not reach: {change}");
    let still = take(false, 0.0, 1.0, 0.0, 9.0, 0.0);
    let ringed = take(false, 0.0, 1.0, 1.0, 9.0, 0.0);
    let moved = |a: &Capture, b: &Capture| {
        let pairs = a.image.pixels.as_chunks::<4>().0.iter().zip(b.image.pixels.as_chunks::<4>().0);
        pairs.filter(|(a, b)| a[0].abs_diff(b[0]) > 8).count()
    };
    assert!(moved(&still, &ringed) > 200, "rain rings the puddles: {}", moved(&still, &ringed));
    assert_eq!(take(false, 0.0, 1.0, 1.0, 9.0, 0.0).image.pixels, ringed.image.pixels, "the same time, the same rings");
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn a_small_bright_sign_lights_what_is_round_it_without_blotches() {
    let mut offscreen = open();
    let cube = |id, at, size: [f32; 3], colour: [f32; 3], glow: [f32; 3]| {
        let mut t = thing(id, at, 1.0, colour);
        t.scale = valkyrie_core::Vec3::from(size);
        t.material = Material { glow, ..Material::default() };
        t
    };
    let things = vec![
        cube(1, [0.0, -0.5, 0.0], [30.0, 1.0, 30.0], [0.3; 3], [0.0; 3]),
        cube(2, [-2.6, 2.0, -1.0], [0.3, 4.0, 8.0], [0.7; 3], [0.0; 3]),
        cube(3, [-2.3, 1.8, -1.0], [0.08, 0.3, 0.3], [0.02; 3], [40.0, 2.0, 1.0]),
    ];
    let sky = valkyrie_render::Sky { night: 1.0, clouds: 0.0, wetness: 1.0, ..Default::default() };
    let sun = Sun { colour: [0.0; 3], ..Sun::default() };
    let snapshot = Snapshot { things, sky, sun, lens: PLAIN, ..Snapshot::default() };
    let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
    let camera = Camera::looking_at([2.0, 2.2, 4.0], [-1.5, 0.8, -1.0], 60.0);
    let size = [640, 360];
    let truth = offscreen.capture_reference(&picture, &camera, size).expect("a reference");
    let fast = offscreen.capture(&picture, &camera, size, Look::Lit).expect("a picture");
    let next = offscreen.capture_next(&picture, &camera, size, Look::Lit).expect("a picture");
    // By chance alone the sign is found too seldom: blotches that crawl, on 900 pixels of this.
    let reds = |c: &Capture| c.image.pixels.as_chunks::<4>().0.iter().map(|p| p[0]).collect::<Vec<_>>();
    let jumping = reds(&fast).iter().zip(reds(&next)).filter(|(a, b)| a.abs_diff(*b) > 6).count();
    let near = likeness(&truth, &fast);
    assert!(jumping < 200 && near > 35.0, "{jumping} pixels jump, {near:.2} dB from the reference");
    assert!(offscreen.messages().unwrap().is_empty());
}

/// The green box of `scene` with a blue pane this opaque standing between it and the eye.
fn behind_a_pane(opacity: f32) -> Vec<Thing> {
    let mut pane = thing(3, [0.0, 1.5, 2.0], 1.0, [0.1, 0.1, 0.9]);
    pane.scale = valkyrie_core::Vec3::new(4.0, 3.0, 0.05);
    pane.material = Material { opacity, ..Material::default() };
    let mut things = scene();
    things.push(pane);
    things
}

#[test]
fn a_see_through_pane_shows_what_is_behind_it() {
    let mut offscreen = open();
    let middle = |capture: Capture| pixel(&capture, 128, 64);
    let bare = middle(capture(&mut offscreen, scene(), Look::Lit));
    let solid = middle(capture(&mut offscreen, behind_a_pane(1.0), Look::Lit));
    let tinted = middle(capture(&mut offscreen, behind_a_pane(0.3), Look::Lit));
    assert!(bare[1] > bare[2].saturating_add(30), "the box is green: {bare:?}");
    assert!(solid[2] > solid[1], "a solid pane hides it in blue: {solid:?}");
    assert!(tinted[1] > solid[1].saturating_add(30) && tinted[2] > bare[2], "green, turned blue: {tinted:?}");
    // In the other looks a pane is a thing like any other, so that it can be told apart.
    let mut named = |things| capture(&mut offscreen, things, Look::Object).at(128, 64).map(|hit| hit.0);
    assert_eq!(named(behind_a_pane(0.3)), Some(2));
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn a_feathered_strip_darkens_the_floor_and_fades_to_its_sides() {
    let mut offscreen = open();
    // A black strip 4 m wide from north to south, a little above the floor.
    let mut strip = thing(9, [0.0, 0.004, 0.0], 1.0, [0.0; 3]);
    strip.scale = valkyrie_core::Vec3::new(4.0, 0.004, 6.0);
    strip.material = Material { opacity: 0.8, feather: true, roughness: 1.0, ..Material::default() };
    let picture = lit_floor(&mut offscreen, vec![strip], Sun::default(), Vec::new());
    let (clear, side, middle) =
        (floor_at(&picture, 4.0, 0.0), floor_at(&picture, 1.6, 0.0), floor_at(&picture, 0.0, 0.0));
    assert!(middle + 60 < clear, "dark in the middle: {middle} against {clear}");
    assert!(side > middle + 20 && side < clear, "fading to the side: {middle} {side} {clear}");
    assert!(middle > 0, "and the floor still shows through");
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn a_see_through_pane_is_lit_by_the_lamps_as_a_solid_one_is() {
    let mut offscreen = open();
    let night = valkyrie_render::Sky { night: 1.0, clouds: 0.0, ..Default::default() };
    let lamp = Lamp { position: [0.0, 2.0, 5.0], strength: 3.0, reach: 12.0, size: 0.1, ..Lamp::default() };
    let camera = Camera::looking_at([2.5, 2.5, 7.0], [0.0, 1.5, 2.0], 45.0);
    // Then the same lamp last of many, the others behind the pane, where they cannot light it.
    let behind = Lamp { position: [0.0, 2.0, -1.0], ..lamp };
    let crowd: Vec<Lamp> = std::iter::repeat_n(behind, 20).chain([lamp]).collect();
    let mut red = |opacity: f32, lamps: &[Lamp]| {
        let mut pane = thing(3, [0.0, 1.5, 2.0], 1.0, [0.8, 0.05, 0.05]);
        pane.scale = valkyrie_core::Vec3::new(3.0, 3.0, 0.05);
        pane.material = Material { opacity, roughness: 1.0, ..Material::default() };
        let sun = Sun { colour: [0.0; 3], ..Sun::default() };
        let snapshot =
            Snapshot { things: vec![pane], sky: night, sun, lamps: lamps.to_vec(), lens: PLAIN, ..Snapshot::default() };
        let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
        let found = offscreen.capture(&picture, &camera, [256, 128], Look::Lit).expect("a picture");
        assert!(offscreen.messages().unwrap().is_empty());
        i32::from(pixel(&found, 128, 64)[0])
    };
    for lamps in [std::slice::from_ref(&lamp), &crowd] {
        let (solid, nearly, faint) = (red(1.0, lamps), red(0.999, lamps), red(0.3, lamps));
        println!("pane under {} lamps: {solid} solid, {nearly} a hair less, {faint} faint", lamps.len());
        assert!(solid > 60 && (solid - nearly).abs() < solid / 4, "{nearly} against {solid}");
        assert!(faint < nearly);
    }
}

#[test]
fn a_cut_out_shows_and_lets_light_through_its_holes() {
    let mut offscreen = open();
    // Solid where the column and the row are both even or both odd, holes elsewhere.
    let checker: Vec<u8> = [255_u8, 0, 0, 255].iter().flat_map(|&solid| [255, 255, 255, solid]).collect();
    let map = offscreen.add_texture(TextureKind::Colour, 2, 2, &checker).unwrap();
    // A red square of 4 m, 3 m above a white floor.
    let mut roof = thing(3, [0.0, 3.0, 0.0], 4.0, [0.8, 0.05, 0.05]);
    roof.shape = Shape::Plane;
    roof.material = Material { colour_map: Some(map), cutout: true, roughness: 1.0, ..Material::default() };
    // The sun stands 45 degrees high in the east: the shadow lies 3 m to the west.
    let sun = Sun { towards: [1.0, 1.0, 0.0], softness: 0.0, ..Sun::default() };
    let picture = lit_floor(&mut offscreen, vec![roof], sun, Vec::new());

    // From above, 11 m from the square: a metre is 20.2 pixels. Its quarters' middles are 1 m
    // from its own.
    let quarter = |x: f32, z: f32| pixel(&picture, (128.0 + x * 20.2) as u32, (64.0 + z * 20.2) as u32);
    let quarters = [quarter(-1.0, -1.0), quarter(1.0, -1.0), quarter(-1.0, 1.0), quarter(1.0, 1.0)];
    println!("quarters of the square: {quarters:?}");
    let red = |p: [u8; 3]| p[0] > 60 && p[1] < p[0] / 2;
    let solid: Vec<bool> = quarters.iter().map(|&p| red(p)).collect();
    assert_eq!(solid.iter().filter(|&&s| s).count(), 2, "two quarters are solid: {quarters:?}");
    assert_eq!(solid[0], solid[3], "and they lie cross-wise");
    // What is seen through a hole is named: the floor, not the square.
    let at = |x: f32, z: f32| picture.at((128.0 + x * 20.2) as u32, (64.0 + z * 20.2) as u32).map(|a| a.0);
    let named = [at(-1.0, -1.0), at(1.0, -1.0)];
    assert_ne!(named[0], named[1]);
    assert!(named.contains(&Some(0)) && named.contains(&Some(1)), "{named:?}");

    // Its shadow is a checker too.
    let shade = [floor_at(&picture, -4.0, -1.0), floor_at(&picture, -4.0, 1.0)];
    println!("its shadow: {shade:?}");
    assert!(i32::from(shade[0]).abs_diff(i32::from(shade[1])) > 60, "{shade:?}");

    // Laid by size and not by the mesh, on a square turned over from left to right: the same.
    let tiled = Material { tile: 4.0, ..roof.material };
    let mut laid = roof;
    (laid.material, laid.scale) = (tiled, valkyrie_core::Vec3::new(-4.0, 1.0, 4.0));
    let picture = lit_floor(&mut offscreen, vec![laid], sun, Vec::new());
    let quarter = |x: f32, z: f32| pixel(&picture, (128.0 + x * 20.2) as u32, (64.0 + z * 20.2) as u32);
    let solid = [quarter(-1.0, -1.0), quarter(1.0, -1.0), quarter(-1.0, 1.0), quarter(1.0, 1.0)].map(red);
    assert!(solid[0] == solid[3] && solid[1] == solid[2] && solid[0] != solid[1], "{solid:?}");
    let shade = [floor_at(&picture, -4.0, -1.0), floor_at(&picture, -4.0, 1.0)];
    assert!(i32::from(shade[0]).abs_diff(i32::from(shade[1])) > 60, "tiled: {shade:?}");

    // A lamp above it, by night: its shadow spreads to twice the size, past what the square
    // hides from above.
    let night = valkyrie_render::Sky { night: 1.0, clouds: 0.0, ..Default::default() };
    let lamp = Lamp { position: [0.0, 6.0, 0.0], strength: 40.0, reach: 20.0, size: 0.02, ..Lamp::default() };
    let mut things = floor_of(Material::default());
    things.push(roof);
    let dark = Sun { colour: [0.0; 3], ..sun };
    let snapshot = Snapshot { things, sky: night, sun: dark, lamps: vec![lamp], ..seen() };
    let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
    let camera = Camera::looking_at([0.0, 14.0, 0.01], [0.0, 0.0, 0.0], 60.0);
    let picture = offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture");
    let shade = [floor_at(&picture, -3.3, -3.0), floor_at(&picture, 3.3, -3.0)];
    println!("its shadow under a lamp: {shade:?}");
    assert!(i32::from(shade[0]).abs_diff(i32::from(shade[1])) > 30, "lamp: {shade:?}");
    assert!(offscreen.messages().unwrap().is_empty());
}

#[test]
fn decals_lie_on_what_faces_them_in_their_own_outline() {
    let mut offscreen = open();
    let half = [255_u8, 255, 255, 255, 255, 255, 255, 0];
    let map = offscreen.add_texture(TextureKind::Colour, 2, 1, &half).unwrap();
    let red = [0.8, 0.02, 0.02];
    let at = |x: f64, z: f64, shape: DecalShape| {
        let size = [2.0, 0.6, 2.0];
        Decal { position: [x, 0.0, z], size, colour: red, shape, ..Decal::default() }
    };
    let decals = vec![
        at(-4.0, 0.0, DecalShape::Square),
        at(-1.0, 0.0, DecalShape::Round),
        Decal { map: Some(map), ..at(2.0, 0.0, DecalShape::Square) },
        // One whose box takes in the side of the block as well as the floor at its foot.
        at(5.0, 0.0, DecalShape::Square),
        at(-1.0, 2.6, DecalShape::Splat),
    ];
    let mut things = floor_of(Material::default());
    things.push(block([6.0, 0.5, 0.0], [1.0, 1.0, 2.0]));
    let mut paint = |decals: Vec<Decal>| {
        let sun = Sun { towards: [0.0, 1.0, 0.0], ..Sun::default() };
        let snapshot = Snapshot { things: things.clone(), sun, decals, ..seen() };
        let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
        let camera = Camera::looking_at([0.0, 14.0, 0.01], [0.0, 0.0, 0.0], 60.0);
        let found = offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture");
        assert!(offscreen.messages().unwrap().is_empty());
        found
    };
    let (bare, painted) = (paint(Vec::new()), paint(decals));
    let red = |capture: &Capture, x: f32, z: f32| {
        let p = colour_at(capture, x, z);
        p[0] > 60 && p[1] < p[0] / 2
    };
    // A square covers its corner, a disc does not.
    assert!(red(&painted, -4.0, 0.0) && red(&painted, -4.8, -0.8) && !red(&bare, -4.0, 0.0));
    assert!(red(&painted, -1.0, 0.0) && !red(&painted, -1.8, -0.8));
    // A picture covers where its texels are solid: its left half.
    assert!(red(&painted, 1.4, 0.0) && !red(&painted, 2.6, 0.0));
    // The floor at the block's foot is painted, the block's top, out of the box, is not.
    assert!(red(&painted, 4.5, 0.0) && !red(&painted, 5.8, 0.0));
    // A splat covers its middle and not the corners of its box.
    assert!(red(&painted, -1.0, 2.6) && !red(&painted, -1.9, 1.7) && !red(&painted, -0.1, 3.5));
    // Nothing is painted outside the boxes.
    assert_eq!(colour_at(&painted, -2.5, 2.5), colour_at(&bare, -2.5, 2.5));

    // Seen from the west, the side of the block faces away from the decal and stays white.
    let sun = Sun { towards: [-1.0, 1.0, 0.0], ..Sun::default() };
    let snapshot = Snapshot { things, sun, decals: vec![at(5.0, 0.0, DecalShape::Square)], ..seen() };
    let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
    let camera = Camera::looking_at([1.5, 1.0, 0.0], [5.5, 0.15, 0.0], 40.0);
    let side = offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture");
    let [r, g, _] = pixel(&side, SIZE[0] / 2, SIZE[1] / 2);
    assert!(g > r / 2 && r > 40, "the side of the block: {r} {g}");
}

#[test]
fn a_cartoon_look_has_flat_light_and_dark_edges() {
    let mut offscreen = open();
    let ball = {
        let mut one = thing(2, [0.0, 1.5, 0.0], 3.0, [0.7, 0.7, 0.7]);
        one.shape = Shape::Ball;
        one.material = Material { roughness: 1.0, ..Material::default() };
        one
    };
    let mut draw = |grade: Grade| {
        let mut things = floor_of(Material::default());
        things.push(ball);
        // A sun from the side: the ball's light runs from full to none across it.
        let sun = Sun { towards: [1.0, 0.6, 0.4], ..Sun::default() };
        let snapshot = Snapshot { things, sun, grade, ..seen() };
        let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
        let camera = Camera::looking_at([0.0, 2.0, 8.0], [0.0, 1.5, 0.0], 45.0);
        let found = offscreen.capture(&picture, &camera, [256, 128], Look::Lit).expect("a picture");
        assert!(offscreen.messages().unwrap().is_empty());
        found
    };
    let real = draw(Grade::default());
    let flat = draw(Grade { bands: 1.5, outline: 1.0, ..Grade::default() });
    // Across the middle of the ball.
    let across = |c: &Capture| (100..156).map(|x| i32::from(pixel(c, x, 64)[1])).collect::<Vec<_>>();
    let changes = |row: &[i32]| row.windows(2).filter(|w| (w[0] - w[1]).abs() > 1).count();
    let (smooth, stepped) = (across(&real), across(&flat));
    println!("real {smooth:?}\nflat {stepped:?}");
    assert!(changes(&smooth) > 3 * changes(&stepped).max(1), "{} {}", changes(&smooth), changes(&stepped));
    // A dark line runs round the ball: going in from the sky side there is a near black pixel.
    let darkest = |c: &Capture| (70..128).map(|x| pixel(c, x, 45)[1]).min().unwrap();
    assert!(darkest(&flat) < 40 && darkest(&real) > 40, "{} {}", darkest(&flat), darkest(&real));
}

#[test]
fn outlines_leave_lines_and_words_alone_and_run_along_every_edge() {
    let mut offscreen = open();
    let mut draw = |outline: f32| {
        let mut things = floor_of(Material::default());
        things.push(block([0.0, 1.0, 0.0], [2.0, 2.0, 2.0]));
        // One line lying over the floor and one note above it.
        let lines = vec![Line { from: [-6.0, 0.05, 3.0], to: [-2.0, 0.05, 3.0], colour: [0.0, 1.0, 0.0] }];
        let notes = vec![Note { at: [2.0, 2.0, 2.0], text: "HELLO".into(), colour: [1.0, 0.0, 1.0] }];
        let sun = Sun { towards: [0.4, 1.0, 0.6], ..Sun::default() };
        let grade = Grade { outline, ..Grade::default() };
        let snapshot = Snapshot { things, lines, notes, sun, grade, ..seen() };
        let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
        let camera = Camera::looking_at([4.0, 5.0, 8.0], [0.0, 1.0, 0.0], 50.0);
        let found = offscreen.capture(&picture, &camera, SIZE, Look::Lit).expect("a picture");
        assert!(offscreen.messages().unwrap().is_empty());
        found
    };
    let (plain, drawn) = (draw(0.0), draw(2.0));
    let all = |c: &Capture, wanted: fn([u8; 3]) -> bool| {
        (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y))).filter(|&(x, y)| wanted(pixel(c, x, y))).count()
    };
    let green: fn([u8; 3]) -> bool = |p| p[1] > 180 && p[0] < 80 && p[2] < 80;
    let purple: fn([u8; 3]) -> bool = |p| p[0] > 180 && p[2] > 180 && p[1] < 80;
    for (name, colour) in [("line", green), ("word", purple)] {
        assert!(all(&plain, colour) > 20, "{name}");
        assert_eq!(all(&drawn, colour), all(&plain, colour), "the outline took pixels of the {name}");
    }
    // Dark where there was none, on the block, the second thing: against the floor that lies behind
    // it, and between pixels of its own, where two faces meet.
    let block = |x: u32, y: u32| plain.at(x, y).map(|a| a.0);
    let (mut behind, mut between) = (0, 0);
    for x in 3..SIZE[0] - 3 {
        for y in 3..SIZE[1] - 3 {
            let new = pixel(&drawn, x, y)[0] < pixel(&plain, x, y)[0] / 2;
            if !new || block(x, y) != Some(1) {
                continue;
            }
            let beside = [(x - 3, y), (x + 3, y), (x, y - 3), (x, y + 3)];
            if beside.iter().all(|&(x, y)| block(x, y) == Some(1)) {
                between += 1;
                continue;
            }
            // An edge with the floor well behind, not where the block stands on it.
            let distance = |x: u32, y: u32| plain.at(x, y).map_or(f32::INFINITY, |a| a.1);
            let here = distance(x, y);
            if beside.iter().any(|&(bx, by)| block(bx, by) == Some(0) && distance(bx, by) > here + 1.0) {
                behind += 1;
            }
        }
    }
    println!("{behind} with the floor behind, {between} between faces");
    assert!(behind > 100 && between > 100, "{behind} with the floor behind, {between} between faces");
}
