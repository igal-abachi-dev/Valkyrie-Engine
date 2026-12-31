//! What physics sees, in pictures.

use std::sync::Arc;
use valkyrie_core::Mark;
use valkyrie_ecs::{Draw, Schedule, World};
use valkyrie_engine::{Camera, Engine, Game, Image, Look, Model, Settings, Shot};
use valkyrie_physics::{
    BoxShape, CapsuleShape, Character, GravityArea, HeightFieldShape, HingeJoint, HullShape, Joint, MeshShape,
    PhysicsArea, RigidBody, SphereShape, Trigger,
};
use valkyrie_scene::Transform;

fn at(x: f64, y: f64, z: f64) -> Transform {
    Transform { position: [x, y, z], ..Transform::default() }
}

/// Two boxes that look alike; only the left one has a collision shape.
struct Gap;

impl Game for Gap {
    fn name(&self) -> &str {
        "gap"
    }

    fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
        valkyrie_physics::register(world)?;
        let model = Model { size: [2.0; 3], ..Model::default() };
        world.spawn((at(-3.0, 1.0, 0.0), model, BoxShape { half: [1.0; 3], ..BoxShape::default() }))?;
        world.spawn((at(3.0, 1.0, 0.0), model))?;
        Ok(())
    }

    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
    }
}

fn shot(look: Look, show: &[&str]) -> Shot {
    let camera = Camera::looking_at([0.0, 1.0, 10.0], [0.0, 1.0, 0.0], 60.0);
    Shot { camera: Some(camera), size: [320, 180], look, show: show.iter().map(|s| (*s).to_string()).collect() }
}

/// Pixels of the colour of a fixed shape's outline, left and right of the middle.
fn orange(image: &Image) -> [usize; 2] {
    let mut found = [0; 2];
    for (n, p) in image.pixels.as_chunks::<4>().0.iter().enumerate() {
        if p[0] == 255 && p[2] == 0 && (139..=141).contains(&p[1]) {
            found[usize::from(n % image.width as usize >= image.width as usize / 2)] += 1;
        }
    }
    found
}

#[cfg(windows)]
#[test]
fn a_later_view_is_drawn_over_an_earlier_one() {
    let mut engine = Engine::start(Settings::default(), Arc::new(Everything)).unwrap();
    engine.tick().unwrap();
    let camera = Camera::looking_at([0.0, 6.0, 12.0], [0.0, 1.0, 0.0], 60.0);
    let mut count = |show: &[&str]| {
        let shot = Shot { camera: Some(camera), ..shot(Look::Collision, show) };
        let image = engine.capture(&shot).unwrap().capture.image;
        // The red of a body that is awake.
        image.pixels.as_chunks::<4>().0.iter().filter(|p| p[0] == 255 && p[1] < 70 && p[2] < 30).count()
    };
    // The look already draws the shapes in their own colours; `sleep` comes after it.
    assert!(count(&["sleep"]) > 100);
}

#[cfg(windows)]
#[test]
fn a_missing_collision_shape_is_visible_in_one_screenshot() {
    let mut engine = Engine::start(Settings::default(), Arc::new(Gap)).unwrap();
    let hash = engine.world().state_hash();
    let plain = engine.capture(&shot(Look::Lit, &[])).unwrap();
    assert_eq!(orange(&plain.capture.image), [0, 0]);
    // Outlines over the picture: round one box, not the other.
    let [left, right] = orange(&engine.capture(&shot(Look::Lit, &["collision"])).unwrap().capture.image);
    assert!(left > 100 && right == 0, "{left} {right}");
    // Only what collides: the other box is not there at all.
    let photo = engine.capture(&shot(Look::Collision, &[])).unwrap();
    let [left, right] = orange(&photo.capture.image);
    assert!(left > 100 && right == 0, "{left} {right}");
    assert!(photo.things.is_empty() && photo.left_out == 0);
    // Looking changes nothing.
    assert_eq!(engine.world().state_hash(), hash);
    assert_eq!(engine.capture(&shot(Look::Lit, &["colision"])).unwrap_err().code(), "ecs.no_such_view");
}

/// One of everything the views draw.
struct Everything;

impl Game for Everything {
    fn name(&self) -> &str {
        "everything"
    }

    fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
        valkyrie_physics::register(world)?;
        let floor = world.spawn((at(0.0, -0.5, 0.0), BoxShape { half: [10.0, 0.5, 10.0], ..BoxShape::default() }))?;
        world.spawn((at(0.0, 3.0, 0.0), SphereShape::default(), RigidBody::default()))?;
        world.spawn((at(2.0, 3.0, 0.0), CapsuleShape::default(), RigidBody::default()))?;
        let points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let hull = HullShape { points: world.stores_mut().add_list(&points) };
        world.spawn((at(4.0, 3.0, 0.0), hull, RigidBody::default()))?;
        let mesh = MeshShape {
            points: world.stores_mut().add_list(&[[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]]),
            triangles: world.stores_mut().add_list(&[0_u32, 1, 2]),
        };
        world.spawn((at(6.0, 0.0, 0.0), mesh))?;
        let heights = world.stores_mut().add_list(&[0.0_f32; 9]);
        world.spawn((at(8.0, 0.0, 0.0), HeightFieldShape { columns: 3, rows: 3, spacing: 1.0, heights }))?;
        world.spawn((at(-2.0, 1.0, 0.0), Character::default()))?;
        let second = world.id(floor).unwrap();
        let swung = world.spawn((at(-4.0, 2.0, 0.0), BoxShape::default(), RigidBody::default()))?;
        let first = world.id(swung).unwrap();
        let joint = Joint { first, second, ..Joint::default() };
        world.spawn((joint, HingeJoint::default()))?;
        world.spawn((at(-6.0, 1.0, 0.0), BoxShape::default(), Trigger {}))?;
        world.spawn((at(0.0, 0.0, 4.0), GravityArea { radius: 2.0, ..GravityArea::default() }))?;
        world.spawn((at(0.0, 0.0, -4.0), PhysicsArea { radius: 3.0, ..PhysicsArea::default() }))?;
        Ok(())
    }

    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
    }
}

#[test]
fn every_view_draws_what_is_there() {
    let mut engine = Engine::start(Settings::default(), Arc::new(Everything)).unwrap();
    engine.tick().unwrap();
    assert_eq!(engine.world().view_names(), ["areas", "collision", "joints", "sleep"]);
    let hash = engine.world().state_hash();
    // collision: 4 boxes and balls of one mark, two capsules of 100, a hull of 6 edges, a
    // triangle and a field of 12 lines. joints: a line, two crosses and a word. areas: the
    // trigger's box, and a ball and a word each for gravity and physics.
    for (view, marks) in [("collision", 225), ("sleep", 108), ("joints", 8), ("areas", 5)] {
        let mut drawn = Vec::new();
        engine.world_mut().view(view, &mut drawn).unwrap();
        assert_eq!(drawn.len(), marks, "{view}");
        assert!(drawn.iter().all(valkyrie_core::Drawing::finite), "{view}");
        // The same marks in the same order, however often it is asked.
        let mut again = Vec::new();
        engine.world_mut().view(view, &mut again).unwrap();
        assert_eq!(drawn, again, "{view}");
    }
    assert_eq!(engine.world().state_hash(), hash);
}

/// Ground with more grid lines than a picture draws, made before a box.
struct Crowded;

impl Game for Crowded {
    fn name(&self) -> &str {
        "crowded"
    }

    fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
        valkyrie_physics::register(world)?;
        let heights = world.stores_mut().add_list(&vec![0.0_f32; 127 * 127]);
        let ground = HeightFieldShape { columns: 127, rows: 127, spacing: 0.5, heights };
        world.spawn((at(-31.5, 0.0, -31.5), ground))?;
        world.spawn((at(-3.0, 1.0, 0.0), BoxShape { half: [1.0; 3], ..BoxShape::default() }))?;
        // More spheres than have room for their three circles.
        for n in 0..300 {
            world.spawn((at(f64::from(n % 20), 20.0, f64::from(n / 20)), SphereShape::default()))?;
        }
        Ok(())
    }

    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
    }
}

#[cfg(windows)]
#[test]
fn a_great_shape_leaves_room_for_every_other() {
    let mut engine = Engine::start(Settings::default(), Arc::new(Crowded)).unwrap();
    let photo = engine.capture(&shot(Look::Collision, &[])).unwrap();
    // The box's own edges, in the air above the ground's lines.
    let [left, _] = orange(&photo.capture.image);
    assert!(left > 100, "{left}");
    assert_eq!(photo.left_out, 0);
    let mut drawn = Vec::new();
    engine.world_mut().view("collision", &mut drawn).unwrap();
    let lines: usize = drawn.iter().map(|d| if matches!(d.mark, Mark::Box { .. }) { 12 } else { 1 }).sum();
    // Spheres count three circles of 24.
    let spheres = drawn.iter().filter(|d| matches!(d.mark, Mark::Sphere { .. })).count();
    assert!(lines + spheres * 71 <= valkyrie_ecs::DRAWN_LINES, "{lines} {spheres}");
}

/// A field that says it is far greater than its list.
struct Claimed;

impl Game for Claimed {
    fn name(&self) -> &str {
        "claimed"
    }

    fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
        valkyrie_physics::register(world)?;
        let heights = world.stores_mut().add_list(&[0.0_f32; 4]);
        for side in [100_000, u32::MAX] {
            let field = HeightFieldShape { columns: side, rows: side, spacing: 1.0, heights };
            world.spawn((at(0.0, 0.0, 0.0), field))?;
        }
        Ok(())
    }

    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
    }
}

#[test]
fn a_height_field_without_its_heights_is_only_named() {
    let mut engine = Engine::start(Settings::default(), Arc::new(Claimed)).unwrap();
    let mut drawn = Vec::new();
    engine.world_mut().view("collision", &mut drawn).unwrap();
    assert_eq!(drawn.len(), 2);
    assert!(drawn.iter().all(|d| matches!(d.mark, Mark::Text { .. })), "{drawn:?}");
}

/// Draws far more than a picture can take.
struct Scribbled;

impl Game for Scribbled {
    fn name(&self) -> &str {
        "scribbled"
    }

    fn register(&self, _: &mut World) -> valkyrie_core::Result<()> {
        Ok(())
    }

    fn systems(&self, schedule: &mut Schedule) {
        schedule.add("scribble", |mut draw: Draw| {
            for n in 0..19_000 {
                let x = f64::from(n % 100) * 0.1 - 5.0;
                draw.line([x, -100.0, 0.0], [x, 100.0, f64::from(n / 100) * 0.01], [1.0; 3]);
            }
            for n in 0..2_000 {
                draw.text([f64::from(n % 10), 1.0, 0.0], "#".repeat(80), [1.0; 3]);
            }
        });
    }
}

#[cfg(windows)]
#[test]
fn drawing_too_much_leaves_some_out_and_still_gives_a_picture() {
    let mut engine = Engine::start(Settings::default(), Arc::new(Scribbled)).unwrap();
    engine.tick().unwrap();
    let photo = engine.capture(&shot(Look::Lit, &[])).unwrap();
    // 1,000 lines and words did not fit the World; most of the words did not fit the picture.
    assert!(photo.left_out > 1_000, "{}", photo.left_out);
}
