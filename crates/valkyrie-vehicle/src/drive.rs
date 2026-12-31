//! Each tick: read the vehicles from the World, solve them side by side, push their bodies.

use crate::components::*;
use crate::desc::{self, VehicleDesc};
use crate::model;
use valkyrie_core::{Drawing, Error, Mark, Mat3, Quat, Result, StableId, ThreadPool, Vec3};
use valkyrie_ecs::{Component, With, Without, World};
use valkyrie_physics::{Driving, RigidBody, Sweep, SweepShape};
use valkyrie_scene::{Parent, Transform};

/// Still this many ticks with nothing asked, a vehicle is put to sleep and costs nothing.
const SLEEP_AFTER: u32 = 60;
const MOST_WHEELS: usize = desc::MAX_WHEELS;

struct Read {
    id: StableId,
    vehicle: Vehicle,
    engine: VehicleEngine,
    gearbox: Gearbox,
    differentials: Differentials,
    anti_roll: AntiRollBars,
    lean: LeanControl,
    tracks: Tracks,
    input: VehicleInput,
    state: VehicleState,
    handling: Handling,
    wet: f32,
}

#[derive(Clone, Copy)]
struct ReadWheel {
    parent: StableId,
    id: StableId,
    wheel: Wheel,
    state: WheelState,
}

/// One vehicle's tick: what goes into the model, and what came out of it.
struct Job<'a> {
    vehicle: &'a Read,
    wheels: &'a [ReadWheel],
    /// Boxed: a model is some 6 KB, and the list of jobs is walked several times.
    done: Result<Option<Box<Ran>>>,
}

/// What a vehicle that ran has to write back.
struct Ran {
    model: model::Vehicle,
    effects: model::Effects,
    chassis: model::Body,
    gravity: Vec3,
    origin: [f64; 3],
    asked: bool,
    /// Ticks it has stood still.
    still: u32,
    /// It was asleep and something woke it.
    woken: bool,
}

/// Everything about a vehicle's tick that changes nothing: looking its body up, checking it and
/// running the model. `None` when it is parked asleep or moved by something else.
fn run(driving: &Driving<'_>, v: &Read, own: &[ReadWheel], dt: f32) -> Result<Option<Box<Ran>>> {
    check(v, own)?;
    let input = controls(v, own)?;
    let (Some(origin), Some(motion)) = (driving.origin(v.id), driving.motion(v.id)) else {
        let fix = "give the chassis a BoxShape or HullShape and a RigidBody";
        return Err(wrong("vehicle.no_body", v.id, "the vehicle has no body".into(), fix));
    };
    if motion.inverse_mass == 0.0 {
        return Ok(None); // kinematic: something else moves it
    }
    let asked = v.input != VehicleInput::default();
    let mut still = v.state.still;
    let woken = motion.asleep;
    if woken {
        // PhysX wakes a vehicle something touches, but wheels are not shapes: it must also wake
        // when a loose thing it stands on moves.
        let ground_moves = own
            .iter()
            .filter(|w| w.state.on_ground)
            .any(|w| driving.motion(w.state.ground).is_some_and(|g| g.inverse_mass > 0.0 && !g.asleep));
        if !asked && !ground_moves {
            return Ok(None);
        }
        still = 0;
    }
    let chassis = body(driving, v.id);
    let gravity = Vec3::from(driving.gravity(v.id));
    let mut model = resume(v, own, input, origin);
    let view = View { driving, vehicle: v.id, gravity };
    let effects = model.step(&view, chassis, dt);
    Ok(Some(Box::new(Ran { model, effects, chassis, gravity, origin, asked, still, woken })))
}

struct View<'a, 'b> {
    driving: &'a Driving<'b>,
    vehicle: StableId,
    gravity: Vec3,
}

fn body(driving: &Driving<'_>, id: StableId) -> model::Body {
    driving.motion(id).map_or(model::Body::FIXED, |m| model::Body {
        centre: Vec3::from(m.centre),
        rotation: Quat::from_array(m.rotation),
        velocity: Vec3::from(m.linear),
        angular: Vec3::from(m.angular),
        inverse_mass: m.inverse_mass,
        inverse_inertia: Mat3::from_cols_array(m.inverse_inertia),
    })
}

impl model::Ground for View<'_, '_> {
    fn body(&self, id: StableId) -> model::Body {
        body(self.driving, id)
    }

    fn cast(
        &self,
        probe: model::Probe,
        origin: Vec3,
        direction: Vec3,
        length: f32,
        up: Vec3,
        min_up: f32,
    ) -> Option<model::Hit> {
        let shape = match probe {
            model::Probe::Ray => SweepShape::Ray,
            model::Probe::Sphere { radius } => SweepShape::Sphere { radius },
            model::Probe::Cylinder { radius, half_width, rotation } => {
                SweepShape::Cylinder { radius, half_width, rotation: rotation.to_array() }
            }
        };
        let sweep = Sweep {
            shape,
            from: origin.to_array(),
            direction: direction.to_array(),
            length,
            up: up.to_array(),
            min_up,
        };
        self.driving.sweep(self.vehicle, &sweep).map(|h| model::Hit {
            body: h.entity,
            distance: h.distance,
            point: Vec3::from(h.position),
            normal: Vec3::from(h.normal),
            friction: h.friction,
        })
    }

    fn gravity(&self) -> Vec3 {
        self.gravity
    }
}

fn wrong(code: &'static str, id: StableId, message: String, fix: &str) -> Error {
    Error::new(code, message, fix).with_entity(id)
}

/// Gives the entities that have `Has` but not `C` the usual `C`, in ID order.
fn complete<Has: Component, C: Component>(world: &mut World) -> Result<()> {
    let mut missing: Vec<StableId> = Vec::new();
    world.query_filtered::<StableId, (With<Has>, Without<C>)>()?.for_each_page(|ids| missing.extend_from_slice(ids));
    missing.sort_unstable();
    for id in missing {
        if let Some(entity) = world.entity(id) {
            world.insert(entity, C::default())?;
        }
    }
    Ok(())
}

fn read(world: &mut World) -> Result<(Vec<Read>, Vec<ReadWheel>)> {
    complete::<Vehicle, VehicleEngine>(world)?;
    complete::<Vehicle, Gearbox>(world)?;
    complete::<Vehicle, Differentials>(world)?;
    complete::<Vehicle, AntiRollBars>(world)?;
    complete::<Vehicle, LeanControl>(world)?;
    complete::<Vehicle, Tracks>(world)?;
    complete::<Vehicle, VehicleInput>(world)?;
    complete::<Vehicle, VehicleState>(world)?;
    complete::<Vehicle, Handling>(world)?;
    complete::<Wheel, WheelState>(world)?;

    let mut vehicles = Vec::new();
    world
        .query::<(
            StableId,
            &Vehicle,
            &VehicleEngine,
            &Gearbox,
            &Differentials,
            &AntiRollBars,
            &LeanControl,
            &Tracks,
            &VehicleInput,
            &VehicleState,
        )>()?
        .for_each_page(|(ids, vehicle, engine, gearbox, differentials, anti_roll, lean, tracks, input, state)| {
            for row in 0..ids.len() {
                vehicles.push(Read {
                    id: ids[row],
                    vehicle: vehicle[row],
                    engine: engine[row],
                    gearbox: gearbox[row],
                    differentials: differentials[row],
                    anti_roll: anti_roll[row],
                    lean: lean[row],
                    tracks: tracks[row],
                    input: input[row],
                    state: state[row],
                    handling: Handling::default(),
                    wet: 0.0,
                });
            }
        });
    vehicles.sort_by_key(|v| v.id);
    // The wettest there is, so that no order of rows can matter.
    let mut wet = 0.0f32;
    world.query::<&RoadWetness>()?.for_each_page(|all| all.iter().for_each(|w| wet = wet.max(w.amount)));
    // Apart from the rest: a query takes no more parts than it already has.
    for v in &mut vehicles {
        v.wet = wet.clamp(0.0, 1.0);
        let handling = world.entity(v.id).and_then(|e| world.get::<Handling>(e));
        v.handling = handling.copied().unwrap_or_default();
    }
    let mut wheels = Vec::new();
    world.query::<(StableId, &Parent, &Wheel, &WheelState)>()?.for_each_page(|(ids, parents, all, states)| {
        for row in 0..ids.len() {
            wheels.push(ReadWheel { parent: parents[row].entity, id: ids[row], wheel: all[row], state: states[row] });
        }
    });
    wheels.sort_by_key(|w| (w.parent, w.wheel.number, w.id));
    Ok((vehicles, wheels))
}

/// What in the description would send the model out of bounds.
fn check(v: &Read, wheels: &[ReadWheel]) -> Result<()> {
    let n = wheels.len();
    let numbered = wheels.iter().zip(0u32..).all(|(w, i)| w.wheel.number == i);
    if n == 0 || n > MOST_WHEELS || !numbered {
        let message = format!("its {n} wheels are not numbered 0 to {}", n.saturating_sub(1));
        return Err(wrong(
            "vehicle.bad_wheels",
            v.id,
            message,
            "give it 1 to 24 child wheels with Wheel.number 0, 1, 2, ...",
        ));
    }
    let bad = |what: &str, fix: &str| Err(wrong("vehicle.bad_setup", v.id, what.into(), fix));
    let wheel = |i: i32| i >= 0 && (i as usize) < n;
    let or_none = |i: i32| i == -1 || wheel(i);
    let d = &v.differentials;
    if d.count > 4 || !(0..d.count as usize).all(|i| or_none(d.left[i]) && or_none(d.right[i])) {
        return bad("Differentials names a wheel it does not have", "use wheel numbers, or -1 for no wheel");
    }
    let bars = &v.anti_roll;
    if bars.count > 4 || !(0..bars.count as usize).all(|i| wheel(bars.left[i]) && wheel(bars.right[i])) {
        return bad("AntiRollBars names a wheel it does not have", "use wheel numbers");
    }
    if v.vehicle.kind > 2 || v.vehicle.cast > 2 {
        return bad("Vehicle.kind and Vehicle.cast are 0, 1 or 2", "see the fields of Vehicle");
    }
    if v.vehicle.kind == 2 {
        let t = &v.tracks;
        for (side, members) in [(0, &t.left), (1, &t.right)] {
            let count = t.count[side] as usize;
            let all = members.iter().take(count.min(12)).all(|&w| (w as usize) < n);
            if count == 0 || count > 12 || !all || t.driven_wheel[side] as usize >= n {
                return bad("Tracks does not list wheels the vehicle has", "list 1 to 12 wheel numbers for each track");
            }
        }
    }
    let g = &v.gearbox;
    if g.forward_gears > 8 || g.reverse_gears > 4 || g.clutch_release_time.is_nan() || g.clutch_release_time <= 0.0 {
        return bad("Gearbox has more gears than it can hold, or no clutch release time", "see the fields of Gearbox");
    }
    let e = &v.engine;
    if !(e.max_rpm > 0.0 && e.min_rpm <= e.max_rpm && e.inertia > 0.0) || e.torque_points > 4 {
        return bad(
            "VehicleEngine needs min_rpm <= max_rpm, inertia above 0 and at most 4 torque points",
            "see VehicleEngine",
        );
    }
    let sound = |w: &ReadWheel| {
        let w = &w.wheel;
        w.radius > 0.0 && w.inertia > 0.0 && w.longitudinal_points <= 4 && w.lateral_points <= 4
    };
    if !wheels.iter().all(sound) {
        return bad("a wheel needs a radius and an inertia above 0 and at most 4 points in a curve", "see Wheel");
    }
    // A scene file is held to these ranges; game code and `Design` are not.
    let h = &v.handling;
    let parts = [h.combined, h.load_sensitivity * 2.0, h.rolling, h.self_steer, h.traction, h.stability];
    let sizes = [h.drag_area, h.downforce_area, h.steer_fade];
    if !parts.iter().all(|x| (0.0..=1.0).contains(x)) || !sizes.iter().all(|x| x.is_finite() && *x >= 0.0) {
        return bad("Handling has a value outside its range", "see the fields of Handling; 0 leaves an effect out");
    }
    Ok(())
}

/// The model's input, after refusing what the vehicle cannot do.
fn controls(v: &Read, wheels: &[ReadWheel]) -> Result<desc::Input> {
    let i = &v.input;
    let in_range = |x: f32, low: f32| x >= low && x <= 1.0;
    let ranges = [
        (i.throttle, 0.0),
        (i.brake, 0.0),
        (i.steer, -1.0),
        (i.handbrake, 0.0),
        (i.left_track, -1.0),
        (i.right_track, -1.0),
        (i.clutch, 0.0),
    ];
    if !ranges.iter().all(|&(x, low)| in_range(x, low)) {
        let fix = "throttle, brake, handbrake and clutch are 0 to 1; steer and the tracks -1 to 1";
        return Err(wrong("vehicle.bad_input", v.id, "VehicleInput is out of range".into(), fix));
    }
    let tracked = v.vehicle.kind == 2;
    let name = ["car", "motorcycle", "tracked vehicle"][usize::from(v.vehicle.kind.min(2))];
    let lacks =
        |control: &str, fix: &str| Err(wrong("vehicle.no_control", v.id, format!("this {name} has no {control}"), fix));
    if tracked {
        if i.throttle != 0.0 || i.reverse || i.steer != 0.0 {
            return lacks("throttle, reverse or steer", "drive with left_track and right_track, -1 to 1");
        }
    } else {
        if i.left_track != 0.0 || i.right_track != 0.0 {
            return lacks("tracks", "drive with throttle and steer");
        }
        if i.handbrake != 0.0 && !wheels.iter().any(|w| w.wheel.handbrake_torque > 0.0) {
            return lacks("handbrake", "use brake");
        }
        if i.reverse && (v.gearbox.reverse_gears == 0 || !v.gearbox.automatic) {
            return lacks("reverse control", "add a reverse gear, or with a manual gearbox set gear to -1");
        }
    }
    if v.gearbox.automatic && (i.gear != 0 || i.clutch != 0.0) {
        return lacks("manual gearbox", "leave gear and clutch at 0");
    }
    Ok(if tracked {
        let strongest = i.left_track.abs().max(i.right_track.abs());
        let way = if i.left_track + i.right_track >= 0.0 { 1.0 } else { -1.0 };
        let ratio = |x: f32| if strongest > 0.0 { way * x / strongest } else { 1.0 };
        desc::Input {
            forward: way * strongest,
            brake: i.brake.max(i.handbrake),
            left_ratio: ratio(i.left_track),
            right_ratio: ratio(i.right_track),
            ..desc::Input::default()
        }
    } else {
        desc::Input {
            forward: if i.reverse { -i.throttle } else { i.throttle },
            right: i.steer,
            brake: i.brake,
            handbrake: i.handbrake,
            ..desc::Input::default()
        }
    })
}

fn curve(points: [[f32; 2]; 4], used: u32) -> desc::Curve {
    desc::Curve { n: used.min(4) as i32, points }
}

fn described(v: &Read, wheels: &[ReadWheel]) -> VehicleDesc {
    let mut d = VehicleDesc {
        kind: i32::from(v.vehicle.kind),
        cast: i32::from(v.vehicle.cast),
        cast_radius: v.vehicle.cast_radius,
        max_pitch_roll: v.vehicle.max_pitch_roll,
        ..VehicleDesc::default()
    };
    for w in wheels {
        let w = &w.wheel;
        d.wheel(desc::WheelDesc {
            position: w.position,
            suspension_direction: w.suspension_direction,
            steering_axis: w.steering_axis,
            radius: w.radius,
            width: w.width,
            suspension_min: w.suspension_min,
            suspension_max: w.suspension_max,
            preload: w.preload,
            spring_mode: i32::from(w.spring_mode),
            spring: w.spring,
            damper: w.damper,
            inertia: w.inertia,
            angular_damping: w.angular_damping,
            max_steer: w.max_steer,
            brake_torque: w.brake_torque,
            handbrake_torque: w.handbrake_torque,
            longitudinal: curve(w.longitudinal, w.longitudinal_points),
            lateral: curve(w.lateral, w.lateral_points),
            track_longitudinal: w.track_longitudinal,
            track_lateral: w.track_lateral,
            wheel_up: w.wheel_up,
            wheel_forward: w.wheel_forward,
            force_point: w.force_point,
            use_force_point: i32::from(w.use_force_point),
        });
    }
    let e = &v.engine;
    d.engine = desc::EngineDesc {
        max_torque: e.max_torque,
        min_rpm: e.min_rpm,
        max_rpm: e.max_rpm,
        inertia: e.inertia,
        angular_damping: e.angular_damping,
        torque: curve(e.torque, e.torque_points),
    };
    let g = &v.gearbox;
    d.transmission = desc::TransmissionDesc {
        automatic: i32::from(g.automatic),
        n_forward: g.forward_gears as i32,
        forward: g.forward,
        n_reverse: g.reverse_gears as i32,
        reverse: g.reverse,
        switch_time: g.switch_time,
        clutch_release_time: g.clutch_release_time,
        switch_latency: g.switch_latency,
        shift_up_rpm: g.shift_up_rpm,
        shift_down_rpm: g.shift_down_rpm,
        clutch_strength: g.clutch_strength,
    };
    let x = &v.differentials;
    for i in 0..x.count as usize {
        d.differential(desc::DifferentialDesc {
            left: x.left[i],
            right: x.right[i],
            ratio: x.ratio[i],
            split: x.split[i],
            limited_slip: x.limited_slip[i],
            torque_ratio: x.torque_ratio[i],
        });
    }
    d.centre_limited_slip = x.centre_limited_slip;
    let h = &v.handling;
    d.handling = desc::HandlingDesc {
        combined: h.combined,
        load_sensitivity: h.load_sensitivity,
        drag_area: h.drag_area,
        downforce_area: h.downforce_area,
        rolling: h.rolling,
        steer_fade: h.steer_fade,
        self_steer: h.self_steer,
        skid_marks: h.skid_marks,
        traction: h.traction,
        stability: h.stability,
        abs: h.abs,
        by_pedal: h.by_pedal,
        wet: v.wet,
    };
    let bars = &v.anti_roll;
    d.n_anti_roll = bars.count as i32;
    for i in 0..bars.count as usize {
        d.anti_roll[i] =
            desc::AntiRollBarDesc { left: bars.left[i], right: bars.right[i], stiffness: bars.stiffness[i] };
    }
    let l = &v.lean;
    d.lean = desc::LeanDesc {
        max_lean: l.max_lean,
        spring: l.spring,
        damping: l.damping,
        integration: l.integration,
        integration_decay: l.integration_decay,
        smoothing: l.smoothing,
    };
    let t = &v.tracks;
    for (side, members) in [(0, &t.left), (1, &t.right)] {
        d.tracks[side] = desc::TrackDesc {
            inertia: t.inertia[side],
            angular_damping: t.angular_damping[side],
            brake_torque: t.brake_torque[side],
            ratio: t.ratio[side],
            driven_wheel: t.driven_wheel[side] as i32,
            n_wheels: t.count[side].min(12) as i32,
            wheels: std::array::from_fn(|k| members[k] as i32),
        };
    }
    d
}

fn relative(point: [f64; 3], origin: [f64; 3]) -> Vec3 {
    let p: [f32; 3] = std::array::from_fn(|i| (point[i] - origin[i]) as f32);
    Vec3::from(p)
}

/// The model as the components left it.
fn resume(v: &Read, wheels: &[ReadWheel], input: desc::Input, origin: [f64; 3]) -> model::Vehicle {
    let s = &v.state;
    let restored = |w: &ReadWheel| {
        let kept = &w.state;
        let mut wheel = model::Wheel::default();
        wheel.angular_velocity = kept.angular_velocity;
        wheel.angle = kept.angle;
        wheel.steer = kept.steer;
        wheel.suspension_length = kept.suspension_length;
        wheel.suspension_impulse = kept.suspension_impulse;
        wheel.stop_impulse = kept.stop_impulse;
        wheel.longitudinal_impulse = kept.longitudinal_impulse;
        wheel.lateral_impulse = kept.lateral_impulse;
        wheel.longitudinal_slip = kept.longitudinal_slip;
        wheel.lateral_slip = kept.lateral_slip;
        wheel.contact = kept.on_ground.then(|| model::Contact {
            body: kept.ground,
            point: relative(kept.point, origin),
            normal: Vec3::from(kept.normal),
            longitudinal: Vec3::ZERO,
            lateral: Vec3::from(kept.lateral),
            ground_velocity: Vec3::ZERO,
            friction: kept.ground_friction,
            plane: 0.0,
        });
        wheel
    };
    let own = v.vehicle.own_gravity;
    let mut model = model::Vehicle {
        desc: described(v, wheels),
        input,
        wheels: wheels.iter().map(restored).collect(),
        rpm: s.rpm,
        gravity: (own != [0.0; 3]).then(|| Vec3::from(own)),
        check_ground_every: v.vehicle.check_ground_every,
        grip: v.vehicle.grip,
        ground_friction: v.vehicle.ground_friction,
        steps: s.steps,
        transmission: model::Transmission {
            gear: s.gear,
            clutch: s.clutch,
            switch_left: s.switch_left,
            release_left: s.release_left,
            latency_left: s.latency_left,
        },
        previous_dt: s.previous_dt,
        track_velocity: s.track_velocity,
        target_lean: Vec3::from(s.target_lean),
        lean_integral: s.lean_integral,
        lean_applied: s.lean_applied,
    };
    model.assign_tracks();
    if !v.gearbox.automatic {
        model.shift(v.input.gear, v.input.clutch);
    }
    model
}

fn keep(m: &model::Vehicle, still: u32) -> VehicleState {
    VehicleState {
        rpm: m.rpm,
        gear: m.transmission.gear,
        clutch: m.transmission.clutch,
        switch_left: m.transmission.switch_left,
        release_left: m.transmission.release_left,
        latency_left: m.transmission.latency_left,
        steps: m.steps,
        previous_dt: m.previous_dt,
        track_velocity: m.track_velocity,
        target_lean: m.target_lean.to_array(),
        lean_integral: m.lean_integral,
        lean_applied: m.lean_applied,
        wheels_on_ground: m.wheels.iter().filter(|w| w.contact.is_some()).count() as u32,
        still,
    }
}

/// How much a tyre has to slide before it leaves rubber on the road: the ratio along the way it
/// rolls, or the angle across it, in radians.
const MARKS_AT: [f32; 2] = [0.2, 0.14];
/// How long a skid mark stays, in s.
const MARK_STAYS: f32 = 20.0;

/// Leaves a stretch of rubber behind a sliding tyre, from where it touched a tick ago to where
/// it touches now. Only for show: it is a drawing, and no part of the World's hash. Nothing is
/// left on a body that can move, as the mark would stay behind in the air.
fn mark_road(world: &mut World, read: &ReadWheel, wheel: &model::Wheel, origin: [f64; 3], dt: f32) {
    let Some(contact) = wheel.contact else { return };
    let sliding = wheel.longitudinal_slip > MARKS_AT[0] || wheel.lateral_slip > MARKS_AT[1];
    if !sliding || !read.state.on_ground || read.state.ground != contact.body {
        return;
    }
    if world.entity(contact.body).is_some_and(|e| world.get::<RigidBody>(e).is_some()) {
        return;
    }
    let p = contact.point.to_array();
    let to: [f64; 3] = std::array::from_fn(|i| origin[i] + f64::from(p[i]));
    let from = read.state.point;
    let length = (0..3).map(|i| (to[i] - from[i]).powi(2)).sum::<f64>().sqrt();
    // Too short to see, or it has been set down somewhere else.
    if !(0.02..3.0).contains(&length) {
        return;
    }
    // The harder it slides, the more rubber it leaves: a quarter of the road hidden, up to three.
    let hard = |slip: f32, starts: f32, most: f32| ((slip - starts) / (most - starts)).clamp(0.0, 1.0);
    let slides = hard(wheel.longitudinal_slip, MARKS_AT[0], 1.0).max(hard(wheel.lateral_slip, MARKS_AT[1], 0.5));
    let (normal, width) = (contact.normal.to_array(), 0.85 * read.wheel.width);
    let mark = Mark::Patch { from, to, normal, width, cover: 0.25 + 0.5 * slides };
    let ticks = (MARK_STAYS / dt) as u32;
    world.draw(Drawing { mark, colour: [0.015; 3], ticks });
}

/// Writes a wheel's state, and its place on the vehicle for whoever draws it.
fn write_wheel(world: &mut World, read: &ReadWheel, wheel: &model::Wheel, origin: [f64; 3]) {
    let Some(entity) = world.entity(read.id) else { return };
    let contact = wheel.contact;
    let state = WheelState {
        angular_velocity: wheel.angular_velocity,
        angle: wheel.angle,
        steer: wheel.steer,
        suspension_length: wheel.suspension_length,
        on_ground: contact.is_some(),
        ground: contact.map_or_else(StableId::default, |c| c.body),
        point: contact.map_or([0.0; 3], |c| {
            let p = c.point.to_array();
            std::array::from_fn(|i| origin[i] + f64::from(p[i]))
        }),
        normal: contact.map_or([0.0; 3], |c| c.normal.to_array()),
        lateral: contact.map_or([0.0; 3], |c| c.lateral.to_array()),
        ground_friction: contact.map_or(0.0, |c| c.friction),
        suspension_impulse: wheel.suspension_impulse,
        stop_impulse: wheel.stop_impulse,
        longitudinal_impulse: wheel.longitudinal_impulse,
        lateral_impulse: wheel.lateral_impulse,
        longitudinal_slip: wheel.longitudinal_slip,
        lateral_slip: wheel.lateral_slip,
    };
    if state != read.state
        && let Some(kept) = world.get_mut::<WheelState>(entity)
    {
        *kept = state;
    }
    let w = &read.wheel;
    let at = Vec3::from(w.position) + Vec3::from(w.suspension_direction) * wheel.suspension_length;
    let steer = Quat::from_axis_angle(Vec3::from(w.steering_axis).normalize_or(Vec3::Y), wheel.steer);
    let axle = Vec3::from(w.wheel_up).cross(Vec3::from(w.wheel_forward)).normalize_or(Vec3::X);
    let turned = steer * Quat::from_axis_angle(axle, wheel.angle);
    if let Some(shown) = world.get::<Transform>(entity).copied() {
        let position = at.to_array().map(f64::from);
        let rotation = turned.to_array();
        if (shown.position != position || shown.rotation != rotation)
            && let Some(transform) = world.get_mut::<Transform>(entity)
        {
            transform.position = position;
            transform.rotation = rotation;
        }
    }
}

pub(crate) fn drive(world: &mut World, driving: &mut Driving<'_>) -> Result<()> {
    let (vehicles, wheels) = read(world)?;
    if vehicles.is_empty() {
        return Ok(());
    }
    let dt = driving.step_seconds();
    let mut jobs: Vec<Job<'_>> = (vehicles.iter())
        .map(|v| {
            let from = wheels.partition_point(|w| w.parent < v.id);
            let to = wheels.partition_point(|w| w.parent <= v.id);
            Job { vehicle: v, wheels: &wheels[from..to], done: Ok(None) }
        })
        .collect();

    let shared = world.shared_pool();
    let pool: &ThreadPool = shared.as_deref().unwrap_or_else(|| ThreadPool::global());
    let seen: &Driving<'_> = driving;
    // A few vehicles to a task: one alone is too little to be worth waking a thread for.
    pool.for_each(jobs.chunks_mut(8).collect(), |jobs: &mut [Job<'_>]| {
        for job in jobs {
            job.done = run(seen, job.vehicle, job.wheels, dt);
        }
    });
    // The first mistake in ID order, before anything is written.
    for job in &mut jobs {
        if job.done.is_err() {
            std::mem::replace(&mut job.done, Ok(None))?;
        }
    }

    for job in &mut jobs {
        let Ok(Some(mut ran)) = std::mem::replace(&mut job.done, Ok(None)) else { continue };
        let id = job.vehicle.id;
        if ran.woken {
            driving.set_asleep(id, false);
        }
        let (model, effects) = (&ran.model, std::mem::take(&mut ran.effects));
        let (linear, angular) = (ran.chassis.velocity, ran.chassis.angular);
        let after = linear + effects.velocity + ran.gravity * dt;
        let still =
            !ran.asked && model.idle() && linear.length() < 0.03 && angular.length() < 0.03 && after.length() < 0.03;
        ran.still = if still { ran.still.saturating_add(1) } else { 0 };
        if ran.still > SLEEP_AFTER {
            driving.set_asleep(id, true);
        } else {
            driving.change_velocity(id, effects.velocity.to_array(), effects.angular.to_array());
            if effects.shift != Vec3::ZERO {
                driving.shift(id, effects.shift.to_array());
            }
            for (ground, linear, angular) in effects.ground {
                driving.change_velocity(ground, linear.to_array(), angular.to_array());
            }
        }
        let state = keep(model, ran.still);
        if let Some(entity) = world.entity(id)
            && state != job_state(world, entity)
            && let Some(kept) = world.get_mut::<VehicleState>(entity)
        {
            *kept = state;
        }
        let marks = job.vehicle.handling.skid_marks;
        for (read, wheel) in job.wheels.iter().zip(&model.wheels) {
            if marks {
                mark_road(world, read, wheel, ran.origin, dt);
            }
            write_wheel(world, read, wheel, ran.origin);
        }
    }
    Ok(())
}

fn job_state(world: &World, entity: valkyrie_ecs::Entity) -> VehicleState {
    world.get::<VehicleState>(entity).copied().unwrap_or_default()
}
