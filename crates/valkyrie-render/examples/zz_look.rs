use valkyrie_core::{Quat, Vec3};
use valkyrie_render::*;
fn main() {
    let out = std::env::args().nth(1).unwrap();
    let mut o = Offscreen::open(&valkyrie_gpu::Settings { debug: true, ..Default::default() }).unwrap();
    let thing = |id, shape, position, scale: [f32; 3], colour, material| Thing {
        id,
        shape,
        position,
        rotation: Quat::IDENTITY,
        scale: Vec3::from_array(scale),
        colour,
        material,
    };
    let m = Material::default();
    let shiny = Material { roughness: 0.15, metal: 1.0, ..m };
    let mut things = vec![
        thing(1, Shape::Box, [0.0, -0.5, 0.0], [60.0, 1.0, 60.0], [0.6, 0.6, 0.6], m),
        thing(2, Shape::Box, [-2.0, 1.0, 0.0], [1.5, 2.0, 1.5], [0.8, 0.2, 0.1], m),
        thing(3, Shape::Ball, [1.0, 0.8, 1.0], [1.6; 3], [0.9, 0.8, 0.5], shiny),
        thing(4, Shape::Box, [3.5, 1.5, -1.0], [0.3, 3.0, 4.0], [0.3, 0.5, 0.9], m),
        thing(5, Shape::Box, [0.0, 3.2, -2.0], [6.0, 0.2, 0.3], [0.9, 0.9, 0.9], m),
    ];
    things.push(thing(6, Shape::Ball, [0.0, 1.6, 2.5], [0.2; 3], [0.0; 3], Material { glow: [8.0, 4.0, 1.0], ..m }));
    let lamps =
        vec![Lamp { position: [0.0, 1.6, 2.5], colour: [1.0, 0.6, 0.2], strength: 4.0, reach: 12.0, size: 0.2 }];
    things.push(thing(
        9,
        Shape::Box,
        [-40.0, -0.4, -20.0],
        [50.0, 1.0, 40.0],
        [0.01, 0.05, 0.07],
        Material { waves: 0.3, ..m },
    ));
    let camera = Camera::looking_at([1.0, 4.0, 14.0], [-3.0, 3.0, 0.0], 70.0);
    for (name, hour) in [("noon", 12.0_f32), ("morning", 8.0), ("sunset", 17.6), ("night", 23.0)] {
        let (sun, night) = daylight(hour);
        let sky = Sky { night, ..Sky::default() };
        let s = Snapshot { things: things.clone(), lamps: lamps.clone(), sun, sky, ..Snapshot::default() };
        let p = Blender::default().picture(o.shapes(), &s, &s, 1.0);
        let c = o.capture(&p, &camera, [640, 400], Look::Lit).unwrap();
        std::fs::write(format!("{out}/{name}.png"), c.image.to_png()).unwrap();
    }
    println!("{:?}", o.messages().unwrap());
}
