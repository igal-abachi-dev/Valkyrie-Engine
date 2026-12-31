//! A car on a block course by the sea, by day, at sunset and by night. It shows what the engine
//! draws so far, in plain shapes.

use valkyrie_game::{Actions, Query, component, game, system};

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

/// The car the player drives.
#[component]
struct Driven {
    /// Where R puts it back.
    #[field(units = "m")]
    home: [f64; 3],
    /// How far up the road it is from there.
    #[field(units = "m")]
    ahead: f64,
}

/// W and S drive both ways: the pedal against the way the car rolls brakes first.
#[system]
fn drive(cars: Query<(&mut Controls, &mut Place, &mut Speed, &mut Driven)>, actions: Actions) {
    let (ahead, back) = (actions.value("forward"), actions.value("back"));
    for (controls, place, speed, driven) in cars {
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
        driven.ahead = place.position[2] - driven.home[2];
    }
}

/// 1, 2 and 3 set the hour; 4 wets the streets and dries them again.
#[system]
fn hours(days: Query<&mut Day>, actions: Actions) {
    for day in days {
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
        }
    }
}

game! {
    components: [Driven],
    systems: [drive, hours],
}
