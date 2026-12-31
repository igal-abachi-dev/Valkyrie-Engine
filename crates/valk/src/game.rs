//! The built-in playground: a few components and systems to work with until games can be
//! written in Wasm (milestone 4).

use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use valkyrie_control::{Action, Command, Question, Values};
use valkyrie_core::Quat;
use valkyrie_core::WorldPos;
use valkyrie_ecs::{Component, FieldKind, Log, Query, Random, Schedule, StableId, Text, Time, Without, World};
use valkyrie_engine::{Game, InStage, Stage};
use valkyrie_physics::{Hit, Probe, Ray, RigidBody, Velocity};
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

/// What every game folder has before its own code: names, physics and vehicles.
pub struct Standard {
    /// The game folder's name.
    pub name: String,
}

impl Game for Standard {
    fn name(&self) -> &str {
        &self.name
    }

    fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
        world.register::<Name>()?;
        valkyrie_physics::register(world)?;
        // Camera rigs: following, chasing, two fighters, shots.
        valkyrie_physics::camera::register(world)?;
        valkyrie_vehicle::register(world)
    }

    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
        valkyrie_physics::camera::add_systems(schedule);
    }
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
        valkyrie_physics::camera::register(world)?;
        world.register::<Wander>()?;
        world.register::<Health>()?;
        world.register::<Poison>().map(drop)
    }

    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
        valkyrie_physics::camera::add_systems(schedule);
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
        "hot_hatch" => Design::hot_hatch(),
        "sport_coupe" => Design::sport_coupe(),
        "electric_sedan" => Design::electric_sedan(),
        "tank" => Design::tank(),
        other => {
            let fix = "use hot_hatch, sport_coupe, electric_sedan, car, car_with_anti_roll_bars, motorcycle or tank";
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

/// The most rays or places in one question.
const MOST_ASKED: usize = 1000;

fn wrong_question(message: impl Into<String>, fix: &str) -> valkyrie_core::Error {
    valkyrie_core::Error::new("api.bad_argument", message, fix)
}

fn triple(json: &Json) -> Option<[f64; 3]> {
    let [x, y, z] = json.as_array()?.as_slice() else { return None };
    Some([x.as_f64()?, y.as_f64()?, z.as_f64()?])
}

fn list_of<'a>(args: &'a Json, name: &str) -> valkyrie_core::Result<&'a [Json]> {
    let list = args[name].as_array().map(Vec::as_slice).unwrap_or_default();
    if list.len() > MOST_ASKED {
        return Err(wrong_question(format!("`{name}` has more than {MOST_ASKED} entries"), "ask in parts"));
    }
    Ok(list)
}

fn ray(json: &Json) -> valkyrie_core::Result<Ray> {
    let fix = "a ray is {\"from\": [x, y, z], \"direction\": [x, y, z], \"distance\": m, \"ignore\": \"id\", \"layers\": bits}; only from is required";
    let map = json.as_object().ok_or_else(|| wrong_question("a ray must be an object", fix))?;
    let mut ray = Ray::default();
    for (key, value) in map {
        let read = match key.as_str() {
            "from" => triple(value).map(|[x, y, z]| ray.from = WorldPos::new(x, y, z)),
            "direction" => triple(value).map(|d| ray.direction = d.map(|x| x as f32)),
            "distance" => value.as_f64().map(|d| ray.distance = d as f32),
            "ignore" => value.as_str().and_then(|s| s.parse().ok()).map(|id| ray.ignore = id),
            "layers" => value.as_u64().and_then(|l| u32::try_from(l).ok()).map(|l| ray.layers = l),
            _ => None,
        };
        read.ok_or_else(|| wrong_question(format!("a ray cannot have this `{key}`"), fix))?;
    }
    if !map.contains_key("from") {
        return Err(wrong_question("a ray needs `from`", fix));
    }
    Ok(ray)
}

fn probe(json: &Json) -> valkyrie_core::Result<Probe> {
    let size = |v: &Json| v.as_f64().map(|x| x as f32).filter(|x| x.is_finite() && *x > 0.0);
    let only = json.as_object().filter(|m| m.len() == 1).and_then(|m| m.iter().next());
    let probe = match only.map(|(kind, value)| (kind.as_str(), value)) {
        Some(("sphere", radius)) => size(radius).map(|radius| Probe::Sphere { radius }),
        Some(("box", half)) => (triple(half).map(|h| h.map(|x| x as f32)))
            .filter(|h| h.iter().all(|x| *x > 0.0))
            .map(|half| Probe::Box { half }),
        Some(("capsule", sizes)) => match sizes.as_array().map(Vec::as_slice) {
            Some([radius, half]) => {
                size(radius).zip(size(half)).map(|(radius, half_height)| Probe::Capsule { radius, half_height })
            }
            _ => None,
        },
        _ => None,
    };
    let fix = "give {\"sphere\": radius}, {\"box\": [half x, y, z]} or {\"capsule\": [radius, half height]}, above 0";
    probe.ok_or_else(|| wrong_question("that is not a shape", fix))
}

fn hits(found: Vec<Option<Hit>>) -> Json {
    let one = |hit: Option<Hit>| {
        hit.map_or(Json::Null, |h| {
            json!({"id": h.entity.to_string(), "position": [h.position.x, h.position.y, h.position.z],
                "normal": h.normal, "distance": h.distance})
        })
    };
    json!({"items": found.into_iter().map(one).collect::<Vec<_>>()})
}

/// What the physics world can be asked. Each question builds the world as it is now.
pub fn questions() -> Vec<Question> {
    const RAYS: (&str, &str, &str) = ("rays", "array", "rays: from, and if wanted direction, distance, ignore, layers");
    const SHAPE: (&str, &str, &str) =
        ("shape", "object", "{sphere: r}, {box: [half x, y, z]} or {capsule: [r, half height]}");
    let rays = |args: &Json| list_of(args, "rays")?.iter().map(ray).collect::<valkyrie_core::Result<Vec<Ray>>>();
    vec![
        Question {
            name: "raycast",
            purpose: "The first thing each ray meets, or null. Down 100 m unless told otherwise.",
            args: &[RAYS],
            answer: Arc::new(move |world, args| Ok(hits(valkyrie_physics::raycasts(world, &rays(args)?)?))),
        },
        Question {
            name: "sweep",
            purpose: "The first thing a shape meets as it is moved along each ray, or null.",
            args: &[SHAPE, RAYS],
            answer: Arc::new(move |world, args| {
                let shape = probe(&args["shape"])?;
                Ok(hits(valkyrie_physics::sweeps(world, shape, &rays(args)?)?))
            }),
        },
        Question {
            name: "overlap",
            purpose: "The IDs of everything a shape overlaps at each place.",
            args: &[SHAPE, ("at", "array", "places, each [x, y, z]")],
            answer: Arc::new(|world, args| {
                let shape = probe(&args["shape"])?;
                let at = list_of(args, "at")?
                    .iter()
                    .map(|p| {
                        triple(p)
                            .map(|[x, y, z]| WorldPos::new(x, y, z))
                            .ok_or_else(|| wrong_question("a place is [x, y, z]", "give three numbers"))
                    })
                    .collect::<valkyrie_core::Result<Vec<_>>>()?;
                let found = valkyrie_physics::overlaps(world, shape, &at, u32::MAX)?;
                let ids = |list: Vec<StableId>| list.iter().map(ToString::to_string).collect::<Vec<_>>();
                Ok(json!({"items": found.into_iter().map(ids).collect::<Vec<_>>()}))
            }),
        },
    ]
}

/// Where the row of vehicle IDs starts.
const VEHICLES: u64 = 0x7665_6869_636c_0000;

/// What `call` commands can run.
pub fn actions() -> Vec<Action> {
    let vehicle = Action {
        name: "vehicle",
        purpose: "Spawns a vehicle with its wheels. Drive it by setting VehicleInput on the entity it returns first.",
        args: &[
            (
                "kind",
                FieldKind::Text,
                "hot_hatch, sport_coupe, electric_sedan, car, car_with_anti_roll_bars, motorcycle or tank",
            ),
            ("x", FieldKind::F64, "where its centre is, m"),
            ("y", FieldKind::F64, "height of its centre: about 0.7 above the ground"),
            ("z", FieldKind::F64, "where its centre is, m"),
            ("heading", FieldKind::F64, "degrees it is turned left from facing +z"),
        ],
        run: Arc::new(vehicle),
    };
    let look = Action {
        name: "look",
        purpose: "Gives the scene a mood: sky, grade, lens, camera rig, and the colours of lamps named key, fill and accent.",
        args: &[(
            "recipe",
            FieldKind::Text,
            "torch_woods, grey_town, neon_rain, candle_house, raw_concrete, golden_coast, ink_rain, painted_dream or smoke_front",
        )],
        run: Arc::new(crate::looks::look),
    };
    vec![
        vehicle,
        look,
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
