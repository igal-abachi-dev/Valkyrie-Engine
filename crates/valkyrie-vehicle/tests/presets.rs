//! Every preset stands still when asked nothing, and its figures are what the reference says.
//!
//! `VALKYRIE_BLESS=1 cargo test -p valkyrie-vehicle --test presets` writes the figures anew.

mod common;

use common::{DT, Rig, pedals, settled, tracks};
use std::fmt::Write as _;
use valkyrie_core::Vec3;
use valkyrie_physics::Sleep;
use valkyrie_vehicle::{Design, VehicleInput};

/// Name, design and the height its centre is put at.
fn presets() -> [(&'static str, Design, f32); 7] {
    [
        ("hot_hatch", Design::hot_hatch(), 0.62),
        ("sport_coupe", Design::sport_coupe(), 0.62),
        ("electric_sedan", Design::electric_sedan(), 0.62),
        ("car", Design::car(), 0.67),
        ("car_with_anti_roll_bars", Design::car_with_anti_roll_bars(), 0.67),
        ("motorcycle", Design::motorcycle(), 0.67),
        ("tank", Design::tank(), 0.6),
    ]
}

#[test]
fn asked_nothing_every_preset_stays_where_it_is() {
    let zero = VehicleInput {
        throttle: 0.0,
        brake: 0.0,
        reverse: false,
        steer: 0.0,
        handbrake: 0.0,
        left_track: 0.0,
        right_track: 0.0,
        gear: 0,
        clutch: 0.0,
    };
    for (name, design, height) in presets() {
        for (what, input) in [("the default input", None), ("every field zero", Some(zero))] {
            let mut r = Rig::new(0.0, 1);
            r.car(&design, Vec3::new(0.0, height, 0.0));
            for _ in 0..600 {
                if let Some(input) = input {
                    r.input(0, input);
                }
                r.step();
            }
            let s = r.state(0);
            let finite = s.position.is_finite() && s.velocity.is_finite() && s.rotation.is_finite();
            assert!(finite, "{name}, {what}: not a number");
            let moved = Vec3::new(s.position.x, 0.0, s.position.z).length();
            assert!(moved < 0.2 && s.velocity.length() < 0.1, "{name}, {what}: moved {moved} m");
            assert!(s.tilt() < 10.0, "{name}, {what}: leans {} degrees", s.tilt());
        }
    }
}

/// Full steer to the right while holding `asked` m/s. Over the last six of fifteen seconds: the
/// mean radius, speed and lean, and whether it slid: went a third as fast sideways as forwards.
fn turning(design: &Design, height: f32, asked: f32) -> (f32, f32, f32, bool) {
    let mut r = settled(0.0, design, height);
    let (mut speed, mut yaw, mut lean, mut ticks, mut slid) = (0.0, 0.0, 0.0, 0.0, false);
    for tick in 0..900 {
        let error = asked - r.state(0).speed();
        let brake = if error < -0.5 { 0.2 } else { 0.0 };
        r.drive(DT, pedals((error * 0.3).clamp(0.0, 0.8), 1.0, brake));
        if tick >= 540 {
            let s = r.state(0);
            speed += s.velocity.length();
            yaw += s.angular.y.abs();
            lean += s.tilt();
            ticks += 1.0;
            slid |= s.velocity.dot(s.rotation * Vec3::X).abs() > s.speed().abs() / 3.0;
        }
    }
    let radius = if yaw > 1.0e-3 { speed / yaw } else { f32::INFINITY };
    (radius, speed / ticks, lean / ticks, slid)
}

#[test]
fn a_control_a_vehicle_lacks_is_refused_by_name() {
    let ask = |design: Design, input: VehicleInput| {
        let mut r = settled(0.0, &design, 0.67);
        r.input(0, input);
        let error = r.engine.tick().err().unwrap_or_else(|| panic!("not refused: {input:?}"));
        (error.code().to_string(), error.message().to_string())
    };
    let zero = VehicleInput::default;
    let mut without_handbrake = Design::car();
    without_handbrake.wheels.iter_mut().for_each(|w| w.handbrake_torque = 0.0);
    for (design, input, says) in [
        (Design::tank(), VehicleInput { throttle: 1.0, ..zero() }, "this tracked vehicle has no throttle"),
        (
            Design::tank(),
            VehicleInput { steer: 0.5, ..zero() },
            "this tracked vehicle has no throttle, reverse or steer",
        ),
        (Design::car(), VehicleInput { left_track: 1.0, ..zero() }, "this car has no tracks"),
        (without_handbrake, VehicleInput { handbrake: 1.0, ..zero() }, "this car has no handbrake"),
        (Design::car(), VehicleInput { gear: 2, ..zero() }, "this car has no manual gearbox"),
    ] {
        let (code, message) = ask(design, input);
        assert_eq!(code, "vehicle.no_control", "{message}");
        assert!(message.contains(says), "{message}");
    }
    let (code, _) = ask(Design::car(), VehicleInput { throttle: 2.0, ..zero() });
    assert_eq!(code, "vehicle.bad_input");
}

#[test]
fn any_control_wakes_a_parked_vehicle() {
    let asleep = |r: &Rig| r.engine.world().get::<Sleep>(r.cars[0]).is_some_and(|s| s.asleep);
    let zero = VehicleInput::default;
    for (name, design, height) in presets() {
        let tracked = name == "tank";
        let controls = [
            ("brake", VehicleInput { brake: 1.0, ..zero() }),
            ("drive", if tracked { tracks(1.0, 1.0, 0.0) } else { VehicleInput { throttle: 1.0, ..zero() } }),
        ];
        for (what, input) in controls {
            let mut r = settled(0.0, &design, height);
            r.drive(5.0, zero());
            assert!(asleep(&r), "{name} did not fall asleep parked");
            r.drive(DT * 2.0, input);
            assert!(!asleep(&r), "{name}: {what} did not wake it");
        }
    }
}

/// The speed it no longer gains on, or what it has after a minute.
fn top_speed(r: &mut Rig, input: VehicleInput) -> f32 {
    let mut before = 0.0;
    for second in 0..60 {
        r.drive(1.0, input);
        let now = r.state(0).speed();
        if second > 5 && now - before < 0.02 {
            return now;
        }
        before = now;
    }
    before
}

/// Metres to stop from `speed`, or `None` when it falls over.
fn stopping(design: &Design, height: f32, speed: f32, drive: VehicleInput) -> Option<f32> {
    let mut r = settled(0.0, design, height);
    for _ in 0..3600 {
        if r.state(0).speed() >= speed {
            break;
        }
        r.drive(DT, drive);
    }
    let distance = r.stop().0;
    (r.state(0).tilt() < 45.0).then_some(distance)
}

fn wheeled(name: &str, design: &Design, height: f32, page: &mut String) {
    let full = pedals(1.0, 0.0, 0.0);
    let mut r = settled(0.0, design, height);
    let to_100 = r.accelerate(100.0 / 3.6);
    let top = top_speed(&mut settled(0.0, design, height), full);
    writeln!(page, "## `{name}`\n").unwrap();
    writeln!(page, "- Top speed: {:.0} km/h.", top * 3.6).unwrap();
    match to_100 {
        Ok(seconds) => writeln!(page, "- From rest to 100 km/h: {seconds:.1} s.").unwrap(),
        Err(_) => writeln!(page, "- Does not reach 100 km/h in a minute.").unwrap(),
    }
    for kmh in [36.0f32, 72.0, 108.0] {
        match stopping(design, height, kmh / 3.6, full) {
            Some(distance) => writeln!(page, "- Stops from {kmh:.0} km/h in {distance:.1} m.").unwrap(),
            None => writeln!(page, "- Falls over braking from {kmh:.0} km/h.").unwrap(),
        }
    }
    writeln!(page, "\n| `steer` 1 at | Turning radius | Speed it holds | Lean or roll |\n|---|---|---|---|").unwrap();
    for asked in [3.0f32, 10.0, 20.0] {
        let (radius, speed, lean, slid) = turning(design, height, asked);
        let radius = if slid { "slides out".to_owned() } else { format!("{radius:.1} m") };
        writeln!(page, "| {asked:.0} m/s | {radius} | {speed:.1} m/s | {lean:.0} deg |").unwrap();
    }
    page.push('\n');
}

fn tank(design: &Design, height: f32, page: &mut String) {
    let both = tracks(1.0, 1.0, 0.0);
    let top = top_speed(&mut settled(0.0, design, height), both);
    writeln!(page, "## `tank`\n").unwrap();
    writeln!(page, "- Top speed: {:.0} km/h.", top * 3.6).unwrap();
    for kmh in [18.0f32, 36.0] {
        if let Some(distance) = stopping(design, height, (kmh / 3.6).min(top * 0.95), both) {
            let reached = kmh.min(top * 0.95 * 3.6);
            writeln!(page, "- Stops from {reached:.0} km/h in {distance:.1} m.").unwrap();
        }
    }
    for (what, left, right) in [("on the spot (`1`, `-1`)", 1.0, -1.0), ("gently (`1`, `0.5`)", 1.0, 0.5)] {
        let mut r = settled(0.0, design, height);
        r.drive(10.0, tracks(left, right, 0.0));
        let s = r.state(0);
        let turning = s.angular.y.abs();
        let radius = if turning > 1.0e-3 { s.speed().abs() / turning } else { f32::INFINITY };
        let rate = turning.to_degrees();
        writeln!(page, "- Turning {what}: {rate:.0} deg/s, radius {radius:.1} m.").unwrap();
    }
    let turns = |left: f32, right: f32| {
        let mut r = settled(0.0, design, height);
        r.drive(3.0, tracks(left, right, 0.0));
        r.state(0).angular.y.abs().to_degrees() > 10.0
    };
    let least = (1..=10u8).map(|i| f32::from(i) / 10.0).find(|&v| turns(-v, v)).expect("turns at full");
    writeln!(page, "- Standing, it turns only with opposite values of {least} or more: smaller ones do nothing.")
        .unwrap();
    if !turns(0.0, 1.0) {
        writeln!(page, "- Standing, one track alone does not move it: use opposite values.").unwrap();
    }
    page.push('\n');
}

const HEAD: &str = "# Vehicles

Written by the test `valkyrie-vehicle/tests/presets.rs`: the figures are measured on a flat floor with grip 1.

## Making and driving one

`edit` with `{\"op\": \"call\", \"name\": \"vehicle\", \"args\": {\"kind\": \"car\", \"x\": 0, \"y\": 0.7, \"z\": 0,
\"heading\": 0}}` makes a vehicle. It needs ground under it: an entity with `Transform` and `BoxShape`. `query` with
`Vehicle` finds it. It drives when you set fields of `VehicleInput` on it and `step`.

- Cars and motorcycles: `throttle`, `brake`, `steer` (right is positive), `handbrake` (the cars' rear wheels, both of the motorcycle's).
- Backwards: `reverse` true, then `throttle`. Braking never selects reverse.
- Tanks: `left_track` and `right_track`, -1 to 1, and `brake`. Opposite signs turn on the spot.
- Every value stays until you change it. All zero rolls freely: set `brake` to 1 to park.

## Which to use

`hot_hatch` (front driven, 8 gears), `sport_coupe` (rear driven, the one that drifts) and
`electric_sedan` (all wheel driven, one gear, the quickest) are built from the published figures of real cars:
a game about driving should start from one of them. `car` and the others follow the samples the driving
model came with.

Every vehicle carries a `Handling` component. In the three it is set; in the others it is all zero, and
you can change it: braking
and cornering share the tyre's grip (`combined`), a loaded tyre grips less for its load
(`load_sensitivity`), air and road slow it (`drag_area`, `rolling`), air presses it down
(`downforce_area`), the wheels turn less at speed (`steer_fade`) and follow a slide (`self_steer`), the
gearbox listens to the pedal (`by_pedal`), and sliding tyres leave marks (`skid_marks`), darker the harder they slide.

The driving helps are in it too, each switchable at any time: `abs`, `traction` (0 to 1) and `stability`
(0 to 1; the handbrake switches it off). The handling is meant to sit between an arcade racer and a
simulator: for a drifting game lower `stability` and `traction`, for an easy one raise them.

## Limits worth knowing

- There is no tyre or brake temperature, tyre wear or damage yet.
- Rain that is only drawn takes no grip: set a `RoadWetness` as well. At 1 a tyre keeps 0.7 of its grip.
- The cars and the motorcycle brake less hard from low speeds, in low gears, than from high ones.
- The motorcycle falls when braked fully while it steers at speed: ease `brake`, or steer straight first.
- With anti-roll bars the car leans less, and slides out at full steer and full throttle at speed.
- A wheel needs ground: a vehicle with `y` far above it falls.

";

#[test]
fn the_reference_states_what_each_preset_does() {
    let mut page = HEAD.to_owned();
    for (name, design, height) in presets() {
        if name == "tank" {
            tank(&design, height, &mut page);
        } else {
            wheeled(name, &design, height, &mut page);
        }
    }
    let page = format!("{}\n", page.trim_end());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference/vehicles.md");
    if std::env::var_os("VALKYRIE_BLESS").is_some() {
        std::fs::write(&path, &page).expect("the page is written");
    }
    let kept = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert!(kept == page, "docs/reference/vehicles.md is out of date: run with VALKYRIE_BLESS=1\n{page}");
}
