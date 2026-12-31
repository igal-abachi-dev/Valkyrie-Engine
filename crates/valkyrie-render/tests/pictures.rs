//! Pictures without a window, on the card of this PC.
#![cfg(windows)]

use valkyrie_core::Quat;
use valkyrie_render::{Blender, Camera, Capture, Look, Offscreen, Shape, Snapshot, Thing};

const SIZE: [u32; 2] = [256, 128];

fn open() -> Offscreen {
    Offscreen::open(&valkyrie_gpu::Settings { debug: true, ..Default::default() }).expect("a card")
}

fn thing(id: u64, position: [f64; 3], scale: f32, colour: [f32; 3]) -> Thing {
    let scale = valkyrie_core::Vec3::splat(scale);
    Thing { id, shape: Shape::Box, position, rotation: Quat::IDENTITY, scale, colour }
}

/// A red floor with its top at y 0, and a green 2 m box standing on it, seen from the south.
fn scene() -> Vec<Thing> {
    let mut floor = thing(1, [0.0, -0.5, 0.0], 1.0, [0.8, 0.1, 0.1]);
    floor.scale = valkyrie_core::Vec3::new(40.0, 1.0, 40.0);
    vec![floor, thing(2, [0.0, 1.0, 0.0], 2.0, [0.1, 0.8, 0.1])]
}

fn capture(offscreen: &mut Offscreen, things: Vec<Thing>, look: Look) -> Capture {
    let snapshot = Snapshot { tick: 0, camera: None, things };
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
