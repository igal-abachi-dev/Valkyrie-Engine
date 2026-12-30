//! Small scenes with textbook answers. Each engine runs at its default solver
//! settings, at 60 Hz.
use crate::engines::{BodyDesc, DT, Engine, Params, create};

fn ball(r: f32, pos: [f32; 3]) -> BodyDesc {
    BodyDesc { shape: 1, motion: 2, half: [r, 0.0, 0.0], pos, ..Default::default() }
}
fn cube(half: [f32; 3], pos: [f32; 3]) -> BodyDesc {
    BodyDesc { motion: 2, half, pos, ..Default::default() }
}
fn floor() -> BodyDesc {
    BodyDesc { half: [500.0, 1.0, 500.0], pos: [0.0, -1.0, 0.0], ..Default::default() }
}

struct Run {
    e: Box<dyn Engine>,
    s: Vec<f32>,
}

impl Run {
    fn new(name: &str, bodies: &[BodyDesc], p: Params) -> Self {
        let mut e = create(name, bodies, &p, 1);
        let mut s = vec![0.0; bodies.len() * 13];
        e.state(&mut s);
        Run { e, s }
    }
    fn step(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.e.step();
        }
        self.e.state(&mut self.s);
    }
    fn body(&self, i: usize) -> &[f32] {
        &self.s[i * 13..(i + 1) * 13]
    }
}

fn pct(measured: f32, truth: f32) -> f32 {
    (measured - truth) / truth * 100.0
}

pub fn run(name: &str) {
    let g = 9.81f32;
    let zero_g = Params { gravity: [0.0; 3], ..Default::default() };
    let report = |test: &str, value: String| println!("{name:7} {test:34} {value}");

    // 1. Free fall for 2 s: distance = g t^2 / 2.
    let mut r = Run::new(name, &[ball(0.5, [0.0, 100.0, 0.0])], Default::default());
    r.step(120);
    let fall = 100.0 - r.body(0)[1];
    report("free fall 2 s, distance error", format!("{:+.3} %", pct(fall, g * 2.0)));

    // 2. Slope by tilting gravity. Friction 0.5 holds below atan(0.5) = 26.6 deg.
    for deg in [20.0f32, 35.0] {
        let (s, c) = deg.to_radians().sin_cos();
        let p = Params { gravity: [g * s, -g * c, 0.0], ..Default::default() };
        let mut r = Run::new(name, &[cube([0.5, 0.25, 0.5], [0.0, 0.25, 0.0]), floor()], p);
        r.step(120);
        let slid = r.body(0)[0];
        if deg < 26.6 {
            report("slope 20 deg, creep (truth 0 m)", format!("{:.4} m", slid));
        } else {
            let truth = 0.5 * g * (s - 0.5 * c) * 4.0;
            report("slope 35 deg, slide distance error", format!("{:+.2} %", pct(slid, truth)));
        }
    }

    // 3. Bounce: restitution 0.8 from 5 m should rebound to 0.64 * 5 = 3.2 m.
    let p = Params { restitution: 0.8, ..Default::default() };
    let mut r = Run::new(name, &[ball(0.5, [0.0, 5.5, 0.0]), floor()], p);
    let (mut hit, mut peak) = (false, 0.0f32);
    for _ in 0..240 {
        r.step(1);
        hit |= r.body(0)[8] > 0.0;
        if hit {
            peak = peak.max(r.body(0)[1] - 0.5);
        }
    }
    report("bounce height e=0.8 error", format!("{:+.1} %", pct(peak, 3.2)));

    // 4. Pendulum, L = 2 m, 10 deg: period and amplitude over 60 s.
    let (s, c) = 10.0f32.to_radians().sin_cos();
    let mut bob = ball(0.1, [2.0 * s, 5.0 - 2.0 * c, 0.0]);
    (bob.pinned, bob.pin) = (1, [0.0, 5.0, 0.0]);
    let mut r = Run::new(name, &[bob], Default::default());
    let (mut last_x, mut crossings, mut late_amp, mut stretch) = (r.body(0)[0], Vec::new(), 0.0f32, 0.0f32);
    for t in 1..=3600 {
        r.step(1);
        let b = r.body(0);
        let x = b[0];
        if last_x > 0.0 && x <= 0.0 {
            crossings.push((t as f32 - 1.0 + last_x / (last_x - x)) * DT);
        }
        last_x = x;
        stretch = stretch.max(((b[0] * b[0] + (b[1] - 5.0) * (b[1] - 5.0)).sqrt() - 2.0).abs());
        if t > 3300 {
            late_amp = late_amp.max(x.abs());
        }
    }
    let period = (crossings[crossings.len() - 1] - crossings[0]) / (crossings.len() - 1) as f32;
    let truth = std::f32::consts::TAU * (2.0f32 / g).sqrt() * (1.0 + 10.0f32.to_radians().powi(2) / 16.0);
    report("pendulum period error", format!("{:+.3} %", pct(period, truth)));
    report("pendulum amplitude after 60 s", format!("{:.1} % of start", late_amp / (2.0 * s) * 100.0));
    report("pendulum rod stretch, worst", format!("{:.5} m", stretch));

    // 5. Elastic head-on collision, masses 1:8, no gravity.
    let p = Params { restitution: 1.0, friction: 0.0, ..zero_g };
    let mut a = ball(0.25, [-3.0, 0.0, 0.0]);
    a.vel = [5.0, 0.0, 0.0];
    let mut r = Run::new(name, &[a, ball(0.5, [0.0, 0.0, 0.0])], p);
    r.step(120);
    let (va, vb) = (r.body(0)[7], r.body(1)[7]);
    report("collision 1:8, momentum error", format!("{:+.3} %", pct(va + 8.0 * vb, 5.0)));
    report("collision 1:8, energy kept (100%)", format!("{:.1} %", (va * va + 8.0 * vb * vb) / 25.0 * 100.0));

    // 6. Stack of 20 cubes for 10 s.
    let mut bodies: Vec<_> = (0..20).map(|i| cube([0.5; 3], [0.0, 0.5 + i as f32, 0.0])).collect();
    bodies.push(floor());
    let mut r = Run::new(name, &bodies, Default::default());
    r.step(600);
    let top = r.body(19);
    report("stack of 20: top sag / drift", format!("{:.4} m / {:.4} m", 19.5 - top[1], (top[0] * top[0] + top[2] * top[2]).sqrt()));

    // 7. Heavy on light, mass ratio 100:1.
    let big = 0.2 * 100.0f32.cbrt();
    let bodies = [cube([0.2; 3], [0.0, 0.2, 0.0]), cube([big; 3], [0.0, 0.4 + big, 0.0]), floor()];
    let mut r = Run::new(name, &bodies, Default::default());
    r.step(600);
    let sink = (0.4 + big - r.body(1)[1]).max(0.0);
    report("100:1 load, sink into light box", format!("{:.4} m (box is 0.4 m)", sink));

    // 8. Fast ball against a 10 cm wall.
    for speed in [30.0f32, 100.0, 300.0] {
        let mut a = ball(0.1, [-10.0, 2.0, 0.0]);
        a.vel = [speed, 0.0, 0.0];
        let wall = BodyDesc { half: [0.05, 4.0, 4.0], pos: [0.0, 2.0, 0.0], ..Default::default() };
        let mut r = Run::new(name, &[a, wall], zero_g);
        r.step(60);
        let through = r.body(0)[0] > 0.0;
        report(&format!("ball at {speed} m/s vs 10 cm wall"), if through { "PASSES THROUGH" } else { "stopped" }.into());
    }

    // 8b. Balls that start at rest and fall 200 m onto a 2 cm plate (about 63 m/s on impact).
    // Several heights, so that no ball is saved by where its last step happens to land.
    let mut bodies: Vec<_> = (0..8).map(|i| ball(0.1, [i as f32 - 3.5, 210.0 + i as f32 * 0.065, 0.0])).collect();
    bodies.push(BodyDesc { half: [8.0, 0.01, 4.0], pos: [0.0, 10.0, 0.0], ..Default::default() });
    let mut r = Run::new(name, &bodies, Default::default());
    r.step(480);
    let through = (0..8).filter(|&i| r.body(i)[1] < 10.0).count();
    report("balls dropped 200 m onto 2 cm plate", format!("{through} of 8 pass through"));

    // 8c. A 1,000 kg box hanging from one weld: does the engine report about its weight?
    let top = BodyDesc { half: [0.5; 3], pos: [0.0, 10.0, 0.0], ..Default::default() };
    let mut r = Run::new(name, &[top, cube([0.5; 3], [0.0, 8.5, 0.0])], Default::default());
    r.e.weld(0, 1);
    r.step(240);
    // Thresholds are tried from high to low; the first that breaks the weld brackets the reading.
    let weight = 9810.0f32;
    let reading = [4.0f32, 2.0, 1.2, 0.8, 0.5, 0.25].iter().find(|&&f| r.e.break_welds(weight * f) > 0);
    report("weld holding 1,000 kg, reported force", match reading {
        Some(f) => format!("above {f} x the weight"),
        None => "below 0.25 x the weight".into(),
    });

    // 9. Spinning box, no gravity: angular momentum and energy must stay constant.
    for gyro in [0, 1] {
        let half = [0.1f32, 0.3, 0.6];
        let mut b = cube(half, [0.0; 3]);
        b.angvel = [0.05, 8.0, 0.05];
        let mut r = Run::new(name, &[b], Params { gyro, ..zero_g });
        let m = 1000.0 * 8.0 * half[0] * half[1] * half[2];
        let inertia = [
            m / 3.0 * (half[1] * half[1] + half[2] * half[2]),
            m / 3.0 * (half[0] * half[0] + half[2] * half[2]),
            m / 3.0 * (half[0] * half[0] + half[1] * half[1]),
        ];
        let measure = |s: &[f32]| {
            let (q, w) = ([s[3], s[4], s[5], s[6]], [s[10], s[11], s[12]]);
            // Rotate the world angular velocity into the body frame.
            let u = [-q[0], -q[1], -q[2]];
            let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
            let t = cross(u, w).map(|v| 2.0 * v);
            let t2 = cross(u, t);
            let local: [f32; 3] = std::array::from_fn(|k| w[k] + q[3] * t[k] + t2[k]);
            let l: f32 = (0..3).map(|k| (inertia[k] * local[k]).powi(2)).sum::<f32>().sqrt();
            let e: f32 = (0..3).map(|k| 0.5 * inertia[k] * local[k] * local[k]).sum();
            (l, e)
        };
        let (l0, e0) = measure(r.body(0));
        let (mut worst_l, mut worst_e) = (0.0f32, 0.0f32);
        for _ in 0..600 {
            r.step(1);
            let (l, e) = measure(r.body(0));
            worst_l = worst_l.max((l / l0 - 1.0).abs());
            worst_e = worst_e.max((e / e0 - 1.0).abs());
        }
        let label = if gyro == 1 { "gyro on" } else { "default" };
        report(&format!("tumbling box ({label}), L drift"), format!("{:.2} % (energy {:.2} %)", worst_l * 100.0, worst_e * 100.0));
    }
}
