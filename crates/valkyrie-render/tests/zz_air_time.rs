#![cfg(windows)]
use valkyrie_core::{Quat, Vec3};
use valkyrie_render::{Blender, Camera, Lamp, Look, Offscreen, Shape, Sky, Snapshot, Sun, Thing};

#[test]
fn time() {
    let mut offscreen = Offscreen::open(&valkyrie_gpu::Settings::default()).expect("a card");
    let thing = |id: u64, position: [f64; 3], scale: Vec3| Thing {
        id, shape: Shape::Box, position, rotation: Quat::IDENTITY, scale, colour: [0.6; 3], ..Thing::default()
    };
    let mut things = vec![thing(1, [0.0, -0.5, 0.0], Vec3::new(200.0, 1.0, 200.0))];
    let mut lamps = Vec::new();
    for i in 0..12u64 {
        for j in 0..6u64 {
            let at = [i as f64 * 6.0 - 33.0, 0.0, -(j as f64) * 8.0];
            things.push(thing(10 + i * 10 + j, [at[0] + 2.0, 1.5, at[2]], Vec3::new(1.0, 3.0, 1.0)));
            let position = [at[0], 4.0, at[2]];
            lamps.push(Lamp { position, strength: 20.0, reach: 12.0, ..Lamp::default() });
        }
    }
    let sky = Sky { night: 1.0, fog: 0.03, ..Sky::default() };
    let sun = Sun { colour: [0.05; 3], ..Sun::default() };
    let snapshot = Snapshot { things, sun, sky, lamps, ..Snapshot::default() };
    let picture = Blender::default().picture(offscreen.shapes(), &snapshot, &snapshot, 1.0);
    let camera = Camera::looking_at([0.0, 3.0, 14.0], [0.0, 2.0, 0.0], 74.0);
    let (mut light, mut sum, mut all) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..120 {
        offscreen.capture(&picture, &camera, [2560, 1440], Look::Lit).expect("a picture");
        let times = offscreen.zz_times();
        let of = |name: &str| times.iter().filter(|t| t.0 == name).map(|t| t.1).sum::<f64>();
        light.push(of("air light"));
        sum.push(of("air sum"));
        all.push(times.iter().map(|t| t.1).sum::<f64>());
    }
    for (name, mut times) in [("air light", light), ("air sum", sum), ("all passes", all)] {
        times.sort_by(f64::total_cmp);
        println!("TIME {name}: typical {:.2} ms, slowest 1% {:.2} ms", times[60], times[118]);
    }
}
