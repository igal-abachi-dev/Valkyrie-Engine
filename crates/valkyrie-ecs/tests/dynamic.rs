//! Components and systems known only by name behave like compiled ones.

use valkyrie_ecs::{
    Component, ComponentSpec, DynAccess, DynColumnAsk, DynQuery, DynRun, DynSystem, Entity, Events, FieldKind,
    FieldSpec, Level, Named, Record, Schedule, StableId, Value, World,
};

/// Where something is heading.
#[derive(Component, Clone, Copy, Default)]
struct Velocity {
    /// Metres a second.
    #[field(units = "m/s")]
    linear: [f32; 3],
}

/// The compiled twin of the run-time `Odometer`.
#[derive(Component, Clone, Copy, Default)]
#[component(name = "Odometer")]
struct Odometer {
    /// Distance so far.
    #[field(units = "m")]
    metres: f64,
    /// Whether it counts.
    on: bool,
}

#[derive(Clone)]
struct Bump {
    who: StableId,
    strength: f32,
}

impl Record for Bump {
    const NAME: &'static str = "Bump";
    const FIELDS: &'static [(&'static str, FieldKind)] = &[("who", FieldKind::Id), ("strength", FieldKind::F32)];
    fn put(&self, field: usize, out: &mut [u8]) {
        match field {
            0 => out.copy_from_slice(&self.who.get().to_le_bytes()),
            _ => out.copy_from_slice(&self.strength.to_le_bytes()),
        }
    }
}

fn field(name: &str, kind: FieldKind, units: &str, default: Option<Value>) -> FieldSpec {
    FieldSpec { name: name.into(), docs: "A field.".into(), kind, units: units.into(), min: None, max: None, default }
}

fn odometer() -> ComponentSpec {
    let fields = vec![field("metres", FieldKind::F64, "m", None), field("on", FieldKind::Bool, "", None)];
    ComponentSpec { name: "Odometer".into(), version: 1, docs: "The compiled twin.".into(), fields }
}

/// Adds up the length of every velocity, and reports each bump.
struct Measure;

fn ask(component: &str, fields: &[(&str, FieldKind)], write: bool) -> DynColumnAsk {
    let fields = fields.iter().map(|&(n, k)| (n.to_string(), k)).collect();
    DynColumnAsk { component: component.into(), fields, write }
}

const SPEED: FieldKind = FieldKind::Array(&FieldKind::F32, 3);

impl DynSystem for Measure {
    fn access(&self) -> DynAccess {
        let columns = vec![
            ask("Velocity", &[("linear", SPEED)], false),
            ask("Odometer", &[("metres", FieldKind::F64), ("on", FieldKind::Bool)], true),
        ];
        let records = vec![("Bump".to_string(), vec![("strength".to_string(), FieldKind::F32)])];
        DynAccess { queries: vec![DynQuery { columns, ..DynQuery::default() }], records, ..DynAccess::default() }
    }

    fn run(&mut self, run: &mut DynRun<'_, '_>) {
        let (mut speeds, mut metres, mut on) = (Vec::new(), Vec::new(), Vec::new());
        let query = &mut run.queries[0];
        query.read(0, 0, &mut speeds);
        query.read(1, 0, &mut metres);
        query.read(1, 1, &mut on);
        let rows = speeds.as_chunks::<12>().0.iter().zip(metres.as_chunks_mut::<8>().0.iter_mut());
        for ((speed, metres), &on) in rows.zip(&on) {
            let x = f32::from_le_bytes(speed[0..4].try_into().unwrap());
            let so_far = f64::from_le_bytes(*metres);
            if on == 1 {
                *metres = (so_far + f64::from(x) / 60.0).to_le_bytes();
            }
        }
        assert!(query.write(1, 0, &metres));
        let mut strengths = Vec::new();
        for i in 0..run.records(0, &mut strengths) {
            let strength = f32::from_le_bytes(strengths[i * 4..][..4].try_into().unwrap());
            run.log(Level::Info, None, None, format!("bump {strength}"));
        }
    }
}

fn world(threads_on: bool, static_twin: bool) -> (World, Schedule) {
    let mut world = World::new(1);
    if !threads_on {
        world.use_pool(std::sync::Arc::new(valkyrie_core::ThreadPool::new(1).unwrap()));
    }
    world.register::<Velocity>().unwrap();
    if static_twin {
        world.register::<Odometer>().unwrap();
    } else {
        world.register_dynamic(&odometer()).unwrap();
    }
    for i in 0..5000u32 {
        let it = world.spawn((Velocity { linear: [i as f32, 0.0, 0.0] },)).unwrap();
        world.add_named(it, "Odometer").unwrap();
        world.set_field(it, "Odometer", "on", &Value::Bool(i % 2 == 0)).unwrap();
    }
    world.insert_resource(Events::<Bump>::default());
    world.publish::<Events<Bump>>().unwrap();
    (world, Schedule::new())
}

#[test]
fn a_run_time_system_reads_compiled_data_and_writes_its_own_on_any_number_of_threads() {
    let hashes: Vec<u64> = [true, false]
        .map(|threads| {
            let (mut world, mut schedule) = world(threads, false);
            schedule.add_dynamic("measure", Measure);
            for _ in 0..3 {
                schedule.run(&mut world).unwrap();
            }
            let mut third = None;
            world.query::<(Entity, &Velocity)>().unwrap().for_each_page(|(all, speeds)| {
                third = third.or(all.iter().zip(speeds).find(|x| x.1.linear[0] == 2.0).map(|x| *x.0));
            });
            let third = third.expect("there is one");
            assert_eq!(world.field(third, "Odometer", "metres").unwrap(), Value::F64(3.0 * 2.0 / 60.0));
            world.state_hash()
        })
        .into();
    assert_eq!(hashes[0], hashes[1]);
}

#[test]
fn a_run_time_component_hashes_like_the_compiled_one() {
    assert_eq!(world(true, true).0.state_hash(), world(true, false).0.state_hash());
}

#[test]
fn only_pages_with_a_changed_row_count_as_changed() {
    fn changed(world: &mut World, since: u64) -> usize {
        let mut count = 0;
        let seen = world.query_since::<StableId, valkyrie_ecs::Changed<Odometer>>(since).unwrap();
        { seen }.for_each_page(|ids| count += ids.len());
        count
    }
    // The compiled twin, so that the query can ask for changes to it.
    let (mut world, mut schedule) = world(true, true);
    schedule.add_dynamic("measure", Measure);
    let before = world.change_stamp();
    schedule.run(&mut world).unwrap();
    assert_eq!(changed(&mut world, before), 5000);

    // With every odometer off the system computes the same bytes, and nothing is written.
    let all: Vec<_> = world.ids().collect();
    for id in all {
        let it = world.entity(id).unwrap();
        world.set_field(it, "Odometer", "on", &Value::Bool(false)).unwrap();
    }
    let before = world.change_stamp();
    schedule.run(&mut world).unwrap();
    assert_eq!(changed(&mut world, before), 0);
}

#[test]
fn a_wrong_field_type_is_refused_before_the_first_tick() {
    struct Wrong;
    impl DynSystem for Wrong {
        fn access(&self) -> DynAccess {
            let columns = vec![ask("Velocity", &[("linear", FieldKind::F32)], false)];
            DynAccess { queries: vec![DynQuery { columns, ..DynQuery::default() }], ..DynAccess::default() }
        }
        fn run(&mut self, _: &mut DynRun<'_, '_>) {}
    }
    let (mut world, mut schedule) = world(true, false);
    schedule.add_dynamic("wrong", Wrong);
    assert_eq!(schedule.build(&mut world).unwrap_err().code(), "ecs.wrong_field_type");
}

#[test]
fn commands_by_name_take_effect_at_the_end_of_the_tick() {
    struct Breed;
    impl DynSystem for Breed {
        fn access(&self) -> DynAccess {
            DynAccess::default()
        }
        fn run(&mut self, run: &mut DynRun<'_, '_>) {
            let on = vec![("on".to_string(), Value::Bool(true))];
            run.commands().spawn_named(vec![Named { component: "Odometer".into(), fields: on }]);
            run.commands().despawn_id(StableId::new(1));
        }
    }
    let mut world = World::new(1);
    world.register_dynamic(&odometer()).unwrap();
    let first = world.spawn_with_id(StableId::new(1), ()).unwrap();
    let mut schedule = Schedule::new();
    schedule.add_dynamic("breed", Breed);
    schedule.run(&mut world).unwrap();
    assert!(!world.is_alive(first));
    assert_eq!(world.ids_with(&["Odometer"]).unwrap().len(), 1);
}

#[test]
fn a_changed_layout_keeps_what_it_can_and_says_what_it_cannot() {
    let mut world = World::new(1);
    world.register_dynamic(&odometer()).unwrap();
    let it = world.spawn(()).unwrap();
    world.add_named(it, "Odometer").unwrap();
    world.set_field(it, "Odometer", "metres", &Value::F64(12.5)).unwrap();
    let held = world.snapshot();

    let fields =
        vec![field("metres", FieldKind::F32, "m", None), field("trips", FieldKind::U32, "1", Some(Value::UInt(3)))];
    let newer = ComponentSpec { fields, ..odometer() };
    assert_eq!(world.register_dynamic(&newer).unwrap_err().code(), "ecs.layout_changed");
    let report = world.change_component(&newer).unwrap();
    assert_eq!(report, ["Odometer.on: dropped", "Odometer.trips: filled with its default"]);
    assert_eq!(world.field(it, "Odometer", "metres").unwrap(), Value::F32(12.5));
    assert_eq!(world.field(it, "Odometer", "trips").unwrap(), Value::UInt(3));
    drop(held);
}

/// Counts its runs in the number the World keeps for it.
struct Counts;

impl DynSystem for Counts {
    fn access(&self) -> DynAccess {
        DynAccess { memory: true, ..DynAccess::default() }
    }

    fn run(&mut self, run: &mut DynRun<'_, '_>) {
        **run.memory.as_mut().expect("asked for") += 1;
    }
}

#[test]
fn what_a_system_remembers_is_part_of_the_world() {
    let counting = || {
        let mut schedule = Schedule::new();
        schedule.add_dynamic("counts", Counts);
        schedule
    };
    let mut world = World::new(1);
    let untouched = world.state_hash();
    let mut schedule = counting();
    schedule.build(&mut world).unwrap();
    assert_eq!(world.state_hash(), untouched, "nothing is remembered yet");
    schedule.run(&mut world).unwrap();
    schedule.run(&mut world).unwrap();
    assert_eq!(world.system_memory("counts"), 2);

    // A copy goes on from there, with a schedule of its own.
    let mut copy = world.fork();
    counting().run(&mut copy).unwrap();
    assert_eq!((copy.system_memory("counts"), world.system_memory("counts")), (3, 2));

    // Forgetting it is a change that can be seen, and leaves it as never remembered.
    let before = world.state_hash();
    world.forget_system_memory("counts");
    assert_eq!(world.system_memory("counts"), 0);
    assert_ne!(world.state_hash(), before);
}

/// Asks for things that cannot be, among one that can.
struct Asks;

impl DynSystem for Asks {
    fn access(&self) -> DynAccess {
        DynAccess::default()
    }

    fn run(&mut self, run: &mut DynRun<'_, '_>) {
        let named = |component: &str, field: &str| Named {
            component: component.into(),
            fields: vec![(field.into(), Value::Bool(true))],
        };
        run.commands().spawn_named(vec![named("Odometre", "on")]);
        run.commands().spawn_named(vec![named("Odometer", "of")]);
        run.commands().spawn_named(vec![named("Odometer", "on")]);
    }
}

#[test]
fn a_command_by_name_that_cannot_be_done_is_logged_and_the_tick_goes_on() {
    let mut world = World::new(1);
    world.register_dynamic(&odometer()).unwrap();
    let mut schedule = Schedule::new();
    schedule.add_dynamic("asks", Asks);
    schedule.run(&mut world).expect("a script's mistake does not stop the engine");
    assert_eq!(world.len(), 1);
    let said: Vec<&str> = world.logs().lines().map(|l| l.message.as_str()).collect();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].contains("Odometre") && said[1].contains("of"), "{said:?}");
}

#[test]
fn a_component_too_large_to_keep_by_the_row_is_refused() {
    let big = field("table", FieldKind::Array(&FieldKind::F64, 1_000_000), "1", None);
    let spec = ComponentSpec { name: "Big".into(), version: 1, docs: "Far too big.".into(), fields: vec![big] };
    let error = World::new(1).register_dynamic(&spec).unwrap_err();
    assert_eq!(error.code(), "ecs.bad_component");
    assert!(error.message().contains("8000000 bytes"), "{error}");
}

#[test]
fn a_change_that_leaves_the_layout_leaves_the_values_alone() {
    let mut world = World::new(1);
    world.register_dynamic(&odometer()).unwrap();
    let mut data = Default::default();
    world.set_data(&mut data, "Odometer", Some(("metres", &Value::F64(3.0)))).unwrap();
    world.spawn_data(StableId::new(1), &data).unwrap();
    let (stamp, hash) = (world.change_stamp(), world.state_hash());
    // Only the docs and a default differ: the code was mended, its data was not.
    let mut spec = odometer();
    spec.docs = "Said better.".into();
    spec.fields[0].default = Some(Value::F64(7.0));
    assert_eq!(world.change_component(&spec).unwrap(), Vec::<String>::new());
    assert_eq!((world.change_stamp(), world.state_hash()), (stamp, hash));
    // What is made from now on starts with the new default.
    let mut data = Default::default();
    world.set_data(&mut data, "Odometer", None).unwrap();
    let new = world.spawn_data(StableId::new(2), &data).unwrap();
    assert_eq!(world.field(new, "Odometer", "metres").unwrap(), Value::F64(7.0));
}

#[test]
fn a_compiled_column_stores_what_differs_and_refuses_what_is_no_value() {
    struct Spoil;
    impl DynSystem for Spoil {
        fn access(&self) -> DynAccess {
            let columns = vec![ask("Odometer", &[("metres", FieldKind::F64), ("on", FieldKind::Bool)], true)];
            DynAccess { queries: vec![DynQuery { columns, ..DynQuery::default() }], ..DynAccess::default() }
        }

        fn run(&mut self, run: &mut DynRun<'_, '_>) {
            let query = &mut run.queries[0];
            let (mut metres, mut on) = (Vec::new(), Vec::new());
            query.read(0, 0, &mut metres);
            query.read(0, 1, &mut on);
            // Every third distance changes, and every switch is turned on but the first of each
            // thousand, which gets a byte that is neither.
            for (row, metres) in metres.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                if row % 3 == 0 {
                    *metres = (row as f64).to_le_bytes();
                }
            }
            for (row, on) in on.iter_mut().enumerate() {
                *on = if row % 1000 == 1 { 2 } else { 1 };
            }
            assert!(query.write(0, 0, &metres));
            assert!(!query.write(0, 1, &on), "2 is no bool");
        }
    }
    let thirds: f64 = (0..5000).step_by(3).map(f64::from).sum();
    // A compiled component and one made at run time are stored differently.
    let hashes = [true, false].map(|compiled| {
        let (mut world, mut schedule) = world(true, compiled);
        schedule.add_dynamic("spoil", Spoil);
        schedule.run(&mut world).unwrap();
        let sum: f64 = (world.column_values("Odometer", "metres").unwrap().into_iter())
            .map(|(_, value)| match value {
                Value::F64(metres) => metres,
                other => panic!("{other} is no distance"),
            })
            .sum();
        let off = (world.column_values("Odometer", "on").unwrap().into_iter())
            .filter(|(_, value)| *value == Value::Bool(false))
            .count();
        // Rows 1, 1001, ... were off at the start, being odd, and keep that.
        assert_eq!((sum, off), (thirds, 5), "compiled: {compiled}");
        world.state_hash()
    });
    assert_eq!(hashes[0], hashes[1]);
}
