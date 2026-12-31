//! Three cars on a block course by the sea, by day, at sunset and by night. It shows what the
//! engine draws and drives so far, in plain shapes.

use valkyrie_game::{Actions, Id, Query, component, game, system};

/// The part of the engine's `VehicleInput` this game sets.
#[component(engine = "VehicleInput")]
struct Controls {
    throttle: f32,
    brake: f32,
    reverse: bool,
    steer: f32,
    handbrake: f32,
}

/// The part of the engine's `Transform` this game uses.
#[component(engine = "Transform")]
struct Place {
    position: [f64; 3],
    rotation: [f32; 4],
}

/// The part of the engine's `Velocity` this game uses.
#[component(engine = "Velocity")]
struct Speed {
    linear: [f32; 3],
}

/// The part of the engine's `Daylight` this game sets.
#[component(engine = "Daylight")]
struct Day {
    hour: f32,
    wetness: f32,
    puddles: f32,
    rain: f32,
}

/// The part of the engine's `RoadWetness` this game sets: rain takes the tyres' grip.
#[component(engine = "RoadWetness")]
struct Roads {
    amount: f32,
}

/// The part of the engine's `FollowCamera` this game sets.
#[component(engine = "FollowCamera")]
struct Follow {
    target: Id,
    distance: f32,
    height: f32,
    pitch: f32,
    turn_with: f32,
    follow: f32,
    widening: f32,
    first_person: bool,
}

/// Whether the camera sits in the driver's seat.
#[component]
struct Eye {
    /// From the driver's seat, not from behind the car.
    inside: bool,
}

/// The part of the engine's `Light` this game sets.
#[component(engine = "Light")]
struct Beam {
    strength: f32,
}

/// A car's headlamp, lit when the day is over.
#[component]
struct Headlight {
    /// Its strength when lit.
    #[field(units = "cd")]
    full: f32,
}

/// The part of the engine's `Handling` this game switches.
#[component(engine = "Handling")]
struct Helps {
    traction: f32,
    stability: f32,
    abs: bool,
}

/// The HUD is not there yet, so this is how the game knows its cars.
#[component]
struct Driven {
    /// The car's own ID, for the camera to follow.
    me: Id,
    /// The point where its driver's eyes are.
    seat: Id,
    /// Its place in the row, from 0.
    #[field(units = "1")]
    number: u32,
    /// Whether the player drives this one.
    active: bool,
    /// The car's own traction and stability control, to put back after they were off.
    #[field(units = "1")]
    traction: f32,
    /// The car's own stability control.
    #[field(units = "1")]
    stability: f32,
    /// Where R puts it back.
    #[field(units = "m")]
    home: [f64; 3],
    /// How far up the road it is from there.
    #[field(units = "m")]
    ahead: f64,
}

/// W and S drive both ways: the pedal against the way the car rolls brakes first.
#[system(after = "swap")]
fn drive(cars: Query<(&mut Controls, &mut Place, &mut Speed, &mut Driven)>, actions: Actions) {
    let (ahead, back) = (actions.value("forward"), actions.value("back"));
    for (controls, place, speed, driven) in cars {
        driven.ahead = place.position[2] - driven.home[2];
        if !driven.active {
            // Parked: held by both brakes.
            (controls.throttle, controls.brake, controls.steer, controls.handbrake) = (0.0, 1.0, 0.0, 1.0);
            continue;
        }
        let [x, y, z, w] = place.rotation;
        let front = [2.0 * (x * z + w * y), 2.0 * (y * z - w * x), 1.0 - 2.0 * (x * x + y * y)];
        let rolling: f32 = (0..3).map(|i| front[i] * speed.linear[i]).sum();
        let (mut throttle, mut brake, mut reverse) = (ahead, 0.0, false);
        if rolling < -1.0 && ahead > 0.0 {
            (throttle, brake) = (0.0, ahead);
        }
        if back > 0.0 {
            if rolling > 1.0 {
                brake = back;
            } else {
                (throttle, reverse) = (back, true);
            }
        }
        controls.throttle = throttle;
        controls.brake = brake;
        controls.reverse = reverse;
        controls.steer = actions.value("steer");
        controls.handbrake = actions.value("handbrake");
        if actions.pressed("put_back") {
            place.position = driven.home;
            place.rotation = [0.0, 0.0, 0.0, 1.0];
            speed.linear = [0.0; 3];
        }
    }
}

/// C moves to the next car and V between behind it and the driver's seat; the camera follows.
#[system]
fn swap(cars: Query<&mut Driven>, cameras: Query<(&mut Follow, &mut Eye)>, actions: Actions) {
    let (next_car, other_view) = (actions.pressed("next_car"), actions.pressed("view"));
    if !next_car && !other_view {
        return;
    }
    let mut all: Vec<&mut Driven> = cars.into_iter().collect();
    all.sort_by_key(|car| car.number);
    let Some(mut now) = all.iter().position(|car| car.active) else { return };
    if next_car {
        all[now].active = false;
        now = (now + 1) % all.len();
        all[now].active = true;
    }
    let (body, seat) = (all[now].me, all[now].seat);
    for (camera, eye) in cameras {
        eye.inside ^= other_view;
        // From the seat the view is fixed to the car; from behind it trails and widens with speed.
        camera.target = if eye.inside { seat } else { body };
        camera.first_person = eye.inside;
        (camera.distance, camera.height, camera.pitch) =
            if eye.inside { (0.0, 0.0, 0.07) } else { (7.2, 1.2, 0.2) };
        (camera.turn_with, camera.follow, camera.widening) =
            if eye.inside { (60.0, 0.0, 0.0) } else { (2.5, 12.0, 0.004) };
    }
}

/// 1, 2 and 3 set the hour; 4 wets the streets and dries them again.
#[system]
fn hours(days: Query<(&mut Day, &mut Roads)>, actions: Actions) {
    for (day, roads) in days {
        if actions.pressed("midday") {
            day.hour = 12.5;
        }
        if actions.pressed("sunset") {
            day.hour = 17.6;
        }
        if actions.pressed("night") {
            day.hour = 22.5;
        }
        if actions.pressed("rain") {
            let wet = if day.wetness > 0.0 { 0.0 } else { 1.0 };
            (day.wetness, day.puddles, day.rain) = (wet, wet * 0.55, wet);
            roads.amount = wet;
        }
    }
}

/// T switches anti-lock brakes, traction and stability control off and on.
#[system(after = "drive")]
fn helps(cars: Query<(&mut Helps, &Driven)>, actions: Actions) {
    if !actions.pressed("helps") {
        return;
    }
    for (helps, driven) in cars {
        let on = !helps.abs;
        helps.abs = on;
        helps.traction = if on { driven.traction } else { 0.0 };
        helps.stability = if on { driven.stability } else { 0.0 };
    }
}

/// Headlamps come on in the evening, and in rain.
#[system(after = "hours")]
fn headlamps(days: Query<&Day>, lamps: Query<(&mut Beam, &Headlight)>) {
    let dark = days.into_iter().any(|day| !(7.0..17.0).contains(&day.hour) || day.rain > 0.0);
    for (beam, lamp) in lamps {
        beam.strength = if dark { lamp.full } else { 0.0 };
    }
}

game! {
    components: [Driven, Headlight, Eye],
    systems: [swap, drive, helps, hours, headlamps],
}
