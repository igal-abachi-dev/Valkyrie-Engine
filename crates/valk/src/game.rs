//! The built-in playground: a few components and systems to work with until games can be
//! written in Wasm (milestone 4).

use std::collections::BTreeMap;
use std::sync::Arc;
use valkyrie_control::{Action, Command, Values};
use valkyrie_core::Quat;
use valkyrie_ecs::{Component, FieldKind, Log, Query, Random, Schedule, StableId, Text, Time, Without, World};
use valkyrie_engine::{Game, InStage, Stage};
use valkyrie_physics::{RigidBody, Velocity};
use valkyrie_scene::{Raw, Transform, describe};
use valkyrie_vehicle::{Design, Wheel};

/// What to call an entity, for people and agents.
#[derive(Component, Clone, Copy, Default)]
struct Name {
    /// The name. It need not be unique.
    name: Text,
}

/// A light.
#[derive(Component, Clone, Copy, Default)]
struct Lamp {
    /// Power drawn.
    #[field(units = "W", min = 0.0, max = 1000.0)]
    watts: f32,
}

/// Changes its own velocity by chance.
#[derive(Component, Clone, Copy, Default)]
struct Wander {
    /// The most the speed along x and z changes in one second.
    #[field(units = "m/s^2", min = 0.0)]
    push: f32,
}

/// How much harm something can take.
#[derive(Component, Clone, Copy, Default)]
struct Health {
    /// Points left.
    #[field(units = "points")]
    points: f32,
}

/// Loses health over time.
#[derive(Component, Clone, Copy, Default)]
struct Poison {
    /// Points lost each second.
    #[field(units = "points/s", min = 0.0)]
    per_second: f32,
}

/// The playground.
pub struct Playground;

fn move_things(mut query: Query<(&Velocity, &mut Transform), Without<RigidBody>>, time: Time) {
    let step = time.step_seconds;
    query.par_for_each_page(|(velocities, mut transforms)| {
        for (velocity, transform) in velocities.iter().zip(transforms.iter_mut()) {
            for i in 0..3 {
                transform.position[i] += f64::from(velocity.linear[i] * step);
            }
        }
    });
}

fn wander(mut query: Query<(&Wander, &mut Velocity)>, mut chance: Random, time: Time) {
    query.for_each_page(|(wanderers, mut velocities)| {
        for (wanderer, velocity) in wanderers.iter().zip(velocities.iter_mut()) {
            let most = wanderer.push * time.step_seconds;
            if most > 0.0 {
                velocity.linear[0] += chance.range_f32(-most, most);
                velocity.linear[2] += chance.range_f32(-most, most);
            }
        }
    });
}

fn poison(mut query: Query<(StableId, &Poison, &mut Health)>, time: Time, mut log: Log) {
    query.for_each_page(|(ids, poisons, mut healths)| {
        for ((id, poison), health) in ids.iter().zip(poisons).zip(healths.iter_mut()) {
            let before = health.points;
            health.points -= poison.per_second * time.step_seconds;
            if before > 0.0 && health.points <= 0.0 {
                log.warn(Some(*id), "health reached zero");
            }
        }
    });
}

impl Game for Playground {
    fn name(&self) -> &str {
        "playground"
    }

    fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
        world.register::<Name>()?;
        world.register::<Lamp>()?;
        // Bodies, shapes, joints and characters, and the `Velocity` everything moving uses.
        valkyrie_physics::register(world)?;
        // Cars, motorcycles and tanks, made by `call vehicle` and driven by `VehicleInput`.
        valkyrie_vehicle::register(world)?;
        world.register::<Wander>()?;
        world.register::<Health>()?;
        world.register::<Poison>().map(drop)
    }

    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
        schedule.add("wander", wander).in_stage(Stage::Game);
        schedule.add("poison", poison).in_stage(Stage::Game);
        schedule.add("move", move_things).in_stage(Stage::Animation);
    }
}

fn number(args: &Values, name: &str) -> f64 {
    match args.get(name) {
        Some(Raw::Word(word)) => word.parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// The commands that make a vehicle preset: its chassis, then a child entity for each wheel.
/// The chassis takes the first free ID of a row kept for vehicles, so that the wheels can name
/// it, and so that the same commands give the same IDs.
fn vehicle(world: &World, args: &Values) -> valkyrie_core::Result<Vec<Command>> {
    let bad = |what: String, fix: &str| Err(valkyrie_core::Error::new("api.bad_argument", what, fix));
    let kind = match args.get("kind") {
        Some(Raw::Word(word) | Raw::Text(word)) => word.as_str(),
        _ => "",
    };
    let design = match kind {
        "car" => Design::car(),
        "car_with_anti_roll_bars" => Design::car_with_anti_roll_bars(),
        "motorcycle" => Design::motorcycle(),
        "tank" => Design::tank(),
        other => {
            let fix = "use car, car_with_anti_roll_bars, motorcycle or tank";
            return bad(format!("there is no vehicle `{other}`"), fix);
        }
    };
    let position = ["x", "y", "z"].map(|name| number(args, name));
    let heading = number(args, "heading").to_radians() as f32;
    if !position.iter().all(|x| x.is_finite()) || !heading.is_finite() {
        return bad("the place is not a number".into(), "give finite x, y, z and heading");
    }
    let at = Transform { position, rotation: Quat::from_rotation_y(heading).to_array(), ..Transform::default() };

    // Built in a World of its own, then read back as the commands that would make it.
    let mut scratch = World::new(0);
    valkyrie_physics::register(&mut scratch)?;
    valkyrie_vehicle::register(&mut scratch)?;
    let chassis = valkyrie_vehicle::spawn(&mut scratch, &design, at)?;
    let chassis = scratch.id(chassis).unwrap_or_default();
    let taken = (1..).map(|n| StableId::new(VEHICLES + n)).find(|id| world.entity(*id).is_none()).unwrap_or_default();
    let mut ids: Vec<StableId> = scratch.ids().filter(|id| *id != chassis).collect();
    ids.sort_unstable_by_key(|id| {
        let wheel = scratch.entity(*id).and_then(|e| scratch.get::<Wheel>(e));
        wheel.map_or(u32::MAX, |w| w.number)
    });
    let mut commands = Vec::with_capacity(ids.len() + 1);
    for id in std::iter::once(chassis).chain(ids) {
        let mut components: BTreeMap<String, Values> = BTreeMap::new();
        for (key, line) in describe(&scratch, id)?.lines {
            // What the engine adds by itself on the first tick.
            let Some((component, field)) = key.split_once('.') else { continue };
            if component == "VehicleState" || component == "WheelState" {
                continue;
            }
            let Some(mut value) = line.value else { continue };
            if component == "Parent" {
                value = Raw::Id(taken);
            }
            components.entry(component.to_string()).or_default().insert(field.to_string(), value);
        }
        commands.push(Command::Spawn { id: (id == chassis).then_some(taken), components });
    }
    Ok(commands)
}

/// Where the row of vehicle IDs starts.
const VEHICLES: u64 = 0x7665_6869_636c_0000;

/// What `call` commands can run.
pub fn actions() -> Vec<Action> {
    let vehicle = Action {
        name: "vehicle",
        purpose: "Spawns a vehicle with its wheels. Drive it by setting VehicleInput on the entity it returns first.",
        args: &[
            ("kind", FieldKind::Text, "car, car_with_anti_roll_bars, motorcycle or tank"),
            ("x", FieldKind::F64, "where its centre is, m"),
            ("y", FieldKind::F64, "height of its centre: about 0.7 above the ground"),
            ("z", FieldKind::F64, "where its centre is, m"),
            ("heading", FieldKind::F64, "degrees it is turned left from facing +z"),
        ],
        run: Arc::new(vehicle),
    };
    vec![
        vehicle,
        Action {
            name: "grid",
            purpose: "Spawns lamps in a grid on the ground.",
            args: &[
                ("x", FieldKind::U32, "lamps along x, at most 100"),
                ("z", FieldKind::U32, "lamps along z, at most 100"),
                ("spacing", FieldKind::F64, "metres between lamps"),
            ],
            run: Arc::new(|_: &World, args: &Values| {
                let (x, z) = (number(args, "x") as u32, number(args, "z") as u32);
                let spacing = number(args, "spacing");
                if x > 100 || z > 100 || !spacing.is_finite() {
                    let fix = "ask for at most 100 by 100, with a finite spacing";
                    return Err(valkyrie_core::Error::new("api.bad_argument", "the grid is too large", fix));
                }
                let lamp = |i: u32, k: u32| {
                    let position = format!("[{}, 0, {}]", f64::from(i) * spacing, f64::from(k) * spacing);
                    let value = |text: &str| text.parse::<Raw>().expect("written here");
                    let parts = [
                        ("Lamp", "watts", value("60")),
                        ("Name", "name", value("\"lamp\"")),
                        ("Transform", "position", value(&position)),
                    ];
                    let components = parts
                        .map(|(c, f, v)| (c.to_string(), Values::from([(f.to_string(), v)])))
                        .into_iter()
                        .collect();
                    Command::Spawn { id: None, components }
                };
                Ok((0..x).flat_map(|i| (0..z).map(move |k| lamp(i, k))).collect())
            }),
        },
    ]
}
