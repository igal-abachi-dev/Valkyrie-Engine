//! What `Handling` adds to a car: a tail that comes round, air and road that slow it, and a
//! gearbox that reads the pedal.

mod common;

use common::*;
use valkyrie_core::Mark;
use valkyrie_vehicle::{Design, Handling, RoadWetness, VehicleInput};

/// The angle between where the car points and where it goes, in degrees.
fn drift(s: &State) -> f32 {
    let forward = s.rotation * valkyrie_core::Vec3::Z;
    let (way, nose) = (s.velocity.x.atan2(s.velocity.z), forward.x.atan2(forward.z));
    let turn = (way - nose + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    turn.abs().to_degrees()
}

/// From 90 km/h: the wheel over and the brake on. The furthest it slid sideways, in degrees.
fn braked_into_a_turn(handling: Handling, brake: f32) -> (f32, f32, f32) {
    let car = Design { handling, ..Design::car() };
    let mut r = settled(0.0, &car, 0.67);
    r.accelerate(25.0).expect("fast enough");
    let start = r.state(0).heading();
    let mut most = 0.0f32;
    for _ in 0..90 {
        r.drive(DT, VehicleInput { brake, steer: 0.35, ..VehicleInput::default() });
        let s = r.state(0);
        if s.velocity.length() > 5.0 {
            most = most.max(drift(&s));
        }
    }
    let s = r.state(0);
    (most, (s.heading() - start).abs().to_degrees(), s.velocity.length())
}

#[test]
fn braking_into_a_turn_brings_the_tail_round() {
    let road = Handling { combined: 0.85, load_sensitivity: 0.15, ..Handling::default() };
    let (rolling, ..) = braked_into_a_turn(road, 0.0);
    let (braked, ..) = braked_into_a_turn(road, 0.4);
    let (plain, ..) = braked_into_a_turn(Handling::default(), 0.4);
    assert!(rolling < 8.0, "without the brake it holds its line: {rolling} degrees");
    assert!(plain < 8.0, "without shared grip the brake changes nothing: {plain} degrees");
    assert!(braked > 14.0 && braked < 35.0, "braking swings it: {braked} degrees");
}

/// How fast it still goes after rolling for `seconds` from 30 m/s with no pedal touched.
fn coasted(handling: Handling, seconds: f32) -> f32 {
    let car = Design { handling, ..Design::car() };
    let mut r = settled(0.0, &car, 0.67);
    r.accelerate(30.0).expect("fast enough");
    r.drive(seconds, VehicleInput::default());
    r.state(0).speed()
}

#[test]
fn air_and_road_slow_it() {
    let road = Handling { drag_area: 0.7, rolling: 0.012, ..Handling::default() };
    let (free, slowed) = (coasted(Handling::default(), 10.0), coasted(road, 10.0));
    // By hand, at 30 m/s and 2014 kg: 0.19 from the air and 0.12 from the road, m/s2.
    let lost = free - slowed;
    assert!(lost > 2.0 && lost < 3.5, "over 10 s the air and road take {lost} m/s");
}

/// The gear and engine speed after holding `throttle` for `seconds`.
fn geared(by_pedal: bool, throttle: f32, seconds: f32) -> Vec<(i32, f32)> {
    let handling = Handling { by_pedal, ..Handling::default() };
    let car = Design { handling, ..Design::car() };
    let mut r = settled(0.0, &car, 0.67);
    (0..(seconds / DT) as usize)
        .map(|_| {
            r.drive(DT, VehicleInput { throttle, ..VehicleInput::default() });
            (r.state(0).gear, r.rpm(0))
        })
        .collect()
}

/// The engine speed just before each change up.
fn changed_at(run: &[(i32, f32)]) -> Vec<f32> {
    run.windows(2).filter(|w| w[1].0 > w[0].0 && w[0].0 > 0).map(|w| w[0].1).collect()
}

#[test]
fn a_light_foot_changes_up_early_and_a_heavy_one_late() {
    let (light, heavy) = (changed_at(&geared(true, 0.35, 12.0)), changed_at(&geared(true, 1.0, 12.0)));
    let old = changed_at(&geared(false, 0.35, 12.0));
    assert!(!light.is_empty() && !heavy.is_empty(), "{light:?} {heavy:?}");
    assert!(light[0] < heavy[0] - 300.0, "light at {light:?}, heavy at {heavy:?}");
    assert!(old.first().is_none_or(|&rpm| rpm > heavy[0] - 100.0), "a plain box knows no pedal: {old:?}");
}

#[test]
fn flooring_it_drops_a_gear_and_the_engine_jumps_to_it() {
    let handling = Handling { by_pedal: true, ..Handling::default() };
    let car = Design { handling, ..Design::car() };
    let mut r = settled(0.0, &car, 0.67);
    r.drive(10.0, VehicleInput { throttle: 0.35, ..VehicleInput::default() });
    let (gear, rpm) = (r.state(0).gear, r.rpm(0));
    r.drive(0.8, VehicleInput { throttle: 1.0, ..VehicleInput::default() });
    let (lower, higher) = (r.state(0).gear, r.rpm(0));
    assert!(lower < gear && higher > rpm * 1.15, "gear {gear} at {rpm}, then gear {lower} at {higher}");
}

/// 0 to 100 km/h in seconds and the metres from there to a stop.
fn timed(car: &Design) -> (f32, f32) {
    let mut r = settled(0.0, car, 0.62);
    let time = r.accelerate(27.78).expect("it gets there");
    let (distance, _) = r.stop();
    (time, distance)
}

#[test]
fn road_cars_keep_their_published_times() {
    // 0 to 100 as published. The braking distance was found for the hatch alone.
    let mut off = Vec::new();
    for (name, car, seconds, metres) in [
        ("hot hatch", Design::hot_hatch(), 5.4, Some(34.0)),
        ("sport coupe", Design::sport_coupe(), 6.3, None),
        ("electric sedan", Design::electric_sedan(), 3.1, None),
    ] {
        let (time, distance) = timed(&car);
        println!("{name}: 0 to 100 km/h {time:.2} s (published {seconds}), 100 to 0 {distance:.1} m");
        let slow = (time / seconds - 1.0_f32).abs() > 0.1;
        let long = metres.is_some_and(|m: f32| (distance / m - 1.0).abs() > 0.1);
        if slow || long || !(28.0..45.0).contains(&distance) {
            off.push(name);
        }
    }
    assert!(off.is_empty(), "off their figures: {off:?}");
}

#[test]
fn the_coupe_braked_into_a_turn_swings_and_can_be_caught() {
    let mut r = settled(0.0, &Design::sport_coupe(), 0.62);
    r.accelerate(25.0).expect("fast enough");
    let mut most = 0.0f32;
    for _ in 0..60 {
        r.drive(DT, VehicleInput { brake: 0.4, steer: 0.45, ..VehicleInput::default() });
        most = most.max(drift(&r.state(0)));
    }
    // Off the brake, the wheel let straight and a little power.
    r.drive(3.0, VehicleInput { throttle: 0.2, ..VehicleInput::default() });
    let after = drift(&r.state(0));
    println!("coupe: swung {most:.1} degrees, {after:.1} after letting go; {:.1} m/s", r.state(0).speed());
    assert!(most > 12.0 && most < 60.0, "it swings: {most} degrees");
    assert!(after < 6.0 && r.state(0).speed() > 8.0, "and comes straight again: {after} degrees");
}

/// The skid marks lying on the road, and how long each stretch is in m.
fn marks(r: &Rig) -> Vec<f64> {
    let drawn = r.engine.world().drawings().items().iter();
    drawn
        .filter_map(|d| match d.mark {
            Mark::Patch { from, to, .. } => Some((0..3).map(|i| (to[i] - from[i]).powi(2)).sum::<f64>().sqrt()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_sliding_tyre_leaves_rubber_behind() {
    let mut r = settled(0.0, &Design::sport_coupe(), 0.62);
    r.accelerate(20.0).expect("fast enough");
    // Pulling away may spin a wheel. Rolling after that leaves nothing more.
    r.drive(0.5, VehicleInput::default());
    let before = marks(&r).len();
    r.drive(0.5, VehicleInput::default());
    assert_eq!(marks(&r).len(), before, "rolling leaves nothing");
    r.drive(1.0, VehicleInput { brake: 0.4, steer: 0.45, ..VehicleInput::default() });
    let left = marks(&r);
    println!("marks: {before} from pulling away, {} after braking into a turn", left.len());
    assert!(left.len() > before + 30, "{} stretches", left.len());
    assert!(left.iter().all(|&length| length < 0.5), "each from one tick to the next: {left:?}");
    let covers: Vec<f32> = (r.engine.world().drawings().items().iter())
        .filter_map(|d| match d.mark {
            Mark::Patch { cover, .. } => Some(cover),
            _ => None,
        })
        .collect();
    let (least, most) = covers.iter().fold((1.0f32, 0.0f32), |(a, b), &c| (a.min(c), b.max(c)));
    assert!(least >= 0.25 && most <= 0.75 && most > least + 0.1, "darker where it slid harder: {least} to {most}");
    // The marks stay, and are not part of what the World is.
    r.drive(1.0, VehicleInput::default());
    assert!(marks(&r).len() >= left.len());
}

/// The car with its driving helps set.
fn helped(design: Design, traction: f32, stability: f32, abs: bool) -> Design {
    Design { handling: Handling { traction, stability, abs, ..design.handling }, ..design }
}

/// The slowest any wheel turned, as a part of the car's speed, and the metres to stop.
fn braked(design: &Design) -> (f32, f32) {
    let mut r = settled(0.0, design, 0.62);
    r.accelerate(30.0).expect("fast enough");
    let start = r.state(0).position;
    let mut slowest = f32::MAX;
    while r.state(0).speed() > 8.0 {
        r.drive(DT, VehicleInput { brake: 1.0, ..VehicleInput::default() });
        let speed = r.state(0).speed();
        slowest = slowest.min(r.wheel_speed(0) * 0.324 / speed);
    }
    (slowest, (r.state(0).position - start).length())
}

#[test]
fn anti_lock_brakes_keep_the_wheels_turning() {
    let (locked, long) = braked(&helped(Design::hot_hatch(), 0.0, 0.0, false));
    let (turning, short) = braked(&helped(Design::hot_hatch(), 0.0, 0.0, true));
    println!("abs: {turning:.2} of the road speed against {locked:.2}; {short:.1} m against {long:.1} m");
    assert!(locked < 0.1 && turning > 0.6, "locked {locked}, with anti-lock {turning}");
    assert!(short < long * 1.02, "{short} m against {long} m");
}

/// The most a coupe slides with the wheel hard over and the pedal down, and its wheels' spin.
fn thrown_about(design: &Design) -> (f32, f32) {
    let mut r = settled(0.0, design, 0.62);
    r.accelerate(12.0).expect("fast enough");
    let (mut slid, mut spun) = (0.0f32, 0.0f32);
    for _ in 0..180 {
        r.drive(DT, VehicleInput { throttle: 1.0, steer: 1.0, ..VehicleInput::default() });
        slid = slid.max(drift(&r.state(0)));
        spun = spun.max(r.wheel_speed(2) * 0.315 - r.state(0).velocity.length());
    }
    (slid, spun)
}

#[test]
fn traction_and_stability_control_keep_a_coupe_from_spinning() {
    let (slid_free, spun_free) = thrown_about(&helped(Design::sport_coupe(), 0.0, 0.0, true));
    let (slid, spun) = thrown_about(&helped(Design::sport_coupe(), 1.0, 1.0, true));
    println!("helps: slides {slid:.0} against {slid_free:.0} degrees, spin {spun:.1} against {spun_free:.1} m/s");
    assert!(spun < spun_free * 0.6, "wheel spin {spun} against {spun_free} m/s");
    assert!(slid < 30.0 && slid < slid_free * 0.6, "slides {slid} against {slid_free} degrees");
}

/// The furthest a road car slides sideways in a turn from 90 km/h with this much brake.
fn slid_in_a_turn(design: &Design, brake: f32) -> f32 {
    let mut r = settled(0.0, design, 0.62);
    r.accelerate(25.0).expect("fast enough");
    let mut most = 0.0f32;
    for _ in 0..90 {
        r.drive(DT, VehicleInput { brake, steer: 0.45, ..VehicleInput::default() });
        most = most.max(drift(&r.state(0)));
    }
    most
}

#[test]
fn braking_into_a_turn_still_loosens_each_road_car() {
    for (name, design, least) in [
        ("hot hatch", Design::hot_hatch(), 5.0),
        ("sport coupe", Design::sport_coupe(), 12.0),
        ("electric sedan", Design::electric_sedan(), 4.0),
    ] {
        let (rolling, braked) = (slid_in_a_turn(&design, 0.0), slid_in_a_turn(&design, 0.4));
        println!("{name}: {braked:.1} degrees braked into a turn, {rolling:.1} without the brake");
        assert!(braked > least && braked < 40.0, "{name}: {braked} degrees");
        assert!(braked > rolling, "{name}: the brake swings it: {braked} against {rolling} degrees");
    }
}

#[test]
fn a_touch_of_brake_does_not_take_the_drive_away() {
    let mut r = settled(0.0, &Design::hot_hatch(), 0.62);
    r.accelerate(10.0).expect("fast enough");
    r.drive(1.5, VehicleInput { throttle: 1.0, brake: 0.01, ..VehicleInput::default() });
    assert!(r.state(0).speed() > 14.0, "it still pulls: {} m/s", r.state(0).speed());
}

#[test]
fn handling_out_of_its_range_is_refused_and_nothing_crashes() {
    for handling in [
        Handling { combined: 1.5, ..Handling::default() },
        Handling { load_sensitivity: f32::NAN, ..Handling::default() },
        Handling { drag_area: -1.0, ..Handling::default() },
    ] {
        let mut r = Rig::new(0.0, 1);
        r.car(&Design { handling, ..Design::sport_coupe() }, valkyrie_core::Vec3::new(0.0, 0.62, 0.0));
        let error = (0..3).find_map(|_| r.engine.tick().err()).expect("refused");
        assert_eq!(error.code(), "vehicle.bad_setup", "{handling:?}: {}", error.message());
    }
}

/// The three road cars braking and turning side by side, with marks on the road.
fn road_traffic(threads: usize) -> u64 {
    let mut r = Rig::new(0.0, threads);
    let designs = [Design::hot_hatch(), Design::sport_coupe(), Design::electric_sedan()];
    for (x, design) in (0..).zip(&designs) {
        r.car(design, valkyrie_core::Vec3::new(x as f32 * 30.0, 0.62, 0.0));
    }
    for tick in 0..420 {
        for car in 0..designs.len() {
            let brake = if tick > 300 { 0.5 } else { 0.0 };
            let steer = if tick > 300 { 0.4 } else { 0.0 };
            r.input(car, VehicleInput { throttle: 1.0 - brake, brake, steer, ..VehicleInput::default() });
        }
        r.step();
    }
    r.engine.world().state_hash()
}

#[test]
fn road_cars_end_up_the_same_on_one_and_eight_threads() {
    assert_eq!(road_traffic(1), road_traffic(8));
}

/// The metres a hot hatch needs from 100 km/h on roads this wet.
fn stops_within(amount: f32) -> f32 {
    let mut r = settled(0.0, &Design::hot_hatch(), 0.62);
    r.world().spawn((RoadWetness { amount },)).expect("the weather");
    r.accelerate(27.78).expect("it gets there");
    r.stop().0
}

#[test]
fn wet_roads_take_grip() {
    let (dry, damp, wet) = (stops_within(0.0), stops_within(0.5), stops_within(1.0));
    println!("wet: stops in {dry:.1} m dry, {damp:.1} m damp, {wet:.1} m wet through");
    assert!(damp > dry * 1.08 && wet > damp * 1.1, "{dry} {damp} {wet}");
    // By hand: 0.7 of the grip, so 1.43 times the metres, less what the air and road give.
    assert!(wet / dry > 1.3 && wet / dry < 1.5, "{wet} against {dry} m");
}

#[test]
fn loose_ground_takes_grip_by_its_friction() {
    let stops = |friction: f32| {
        let mut r = settled(0.0, &Design::hot_hatch(), 0.62);
        // A road of this surface, a hair over the floor.
        r.fixed(
            [50.0, 0.5, 2000.0],
            valkyrie_core::Vec3::new(0.0, -0.499, 0.0),
            valkyrie_core::Quat::IDENTITY,
            friction,
        );
        r.accelerate(20.0).expect("it gets there");
        r.stop().0
    };
    let (tarmac, gravel) = (stops(1.0), stops(0.5));
    println!("ground: stops from 72 km/h in {tarmac:.1} m on tarmac, {gravel:.1} m on gravel");
    assert!(gravel > tarmac * 1.2, "{gravel} against {tarmac} m");
}
