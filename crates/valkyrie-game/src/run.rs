//! Turns the bytes of one call into the parameters of a system, and what it did back into
//! bytes. The layout of both is `valkyrie_core::abi`.

use crate::query::{Data, Filter, Query};
use crate::{Component, Game};
use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use valkyrie_core::abi::{ColumnDef, QueryDef, Reader, RecordDef, SystemDef, Writer};
use valkyrie_core::{Drawing, Mark};
use valkyrie_core::{Result, Rng, StableId, hash_str};

/// What arrived for one call: the parts, not yet turned into values.
#[doc(hidden)]
pub struct Input<'a> {
    time: Time,
    random: Option<Rng>,
    queries: std::vec::IntoIter<(Vec<StableId>, &'a [u8])>,
    records: std::vec::IntoIter<(usize, &'a [u8])>,
}

/// What a call leaves behind.
#[doc(hidden)]
#[derive(Default)]
pub struct Output {
    random: Option<Rng>,
    queries: Writer,
    commands: Writer,
    command_count: u32,
    log: Writer,
    log_count: u32,
    draw: Writer,
    draw_count: u32,
}

fn row_size(columns: &[ColumnDef]) -> usize {
    columns.iter().flat_map(|c| &c.fields).map(|f| f.1.size()).sum()
}

impl<'a> Input<'a> {
    fn parse(def: &SystemDef, bytes: &'a [u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let tick = reader.u64()?;
        let step_seconds = reader.f32()?;
        let random = if def.random {
            Some(Rng::from_state([reader.u64()?, reader.u64()?, reader.u64()?, reader.u64()?]))
        } else {
            None
        };
        let mut queries = Vec::new();
        for query in &def.queries {
            let rows = reader.u32()? as usize;
            let ids = reader.raw(rows * 8)?;
            let ids = ids.as_chunks::<8>().0.iter().map(|&b| StableId::new(u64::from_le_bytes(b)));
            queries.push((ids.collect(), reader.raw(rows * row_size(&query.columns))?));
        }
        let mut records = Vec::new();
        for record in &def.records {
            let count = reader.u32()? as usize;
            let size: usize = record.fields.iter().map(|f| f.1.size()).sum();
            records.push((count, reader.raw(count * size)?));
        }
        reader.end()?;
        let time = Time { tick, step_seconds };
        Ok(Input { time, random, queries: queries.into_iter(), records: records.into_iter() })
    }
}

impl Output {
    fn finish(self) -> Vec<u8> {
        let mut writer = Writer::default();
        if let Some(rng) = self.random {
            rng.state().iter().for_each(|&word| writer.u64(word));
        }
        writer.raw(&self.queries.0);
        writer.u32(self.command_count);
        writer.raw(&self.commands.0);
        writer.u32(self.log_count);
        writer.raw(&self.log.0);
        writer.u32(self.draw_count);
        writer.raw(&self.draw.0);
        writer.0
    }
}

/// A type a system function may take: [`Query`], [`Commands`], [`Events`], [`Actions`], [`Tuning`],
/// [`Random`], [`Time`], [`Log`] or [`Draw`].
pub trait Param {
    #[doc(hidden)]
    type Item<'a>;
    #[doc(hidden)]
    type State;
    #[doc(hidden)]
    fn describe(def: &mut SystemDef);
    #[doc(hidden)]
    fn decode(input: &mut Input<'_>) -> Result<Self::State>;
    #[doc(hidden)]
    fn make(state: &mut Self::State) -> Self::Item<'_>;
    #[doc(hidden)]
    fn encode(state: Self::State, output: &mut Output);
}

impl<D: Data + 'static, F: Filter + 'static> Param for Query<'_, D, F> {
    type Item<'a> = Query<'a, D, F>;
    type State = (usize, D::Store);

    fn describe(def: &mut SystemDef) {
        let mut query = QueryDef::default();
        D::describe(&mut query.columns);
        F::describe(&mut query);
        def.queries.push(query);
    }

    fn decode(input: &mut Input<'_>) -> Result<Self::State> {
        let (ids, bytes) = input.queries.next().expect("one part for each query");
        let mut reader = Reader::new(bytes);
        let store = D::decode(&ids, &mut reader)?;
        reader.end()?;
        Ok((ids.len(), store))
    }

    fn make(state: &mut Self::State) -> Self::Item<'_> {
        Query::new(&mut state.1, state.0)
    }

    fn encode(state: Self::State, output: &mut Output) {
        D::encode(&state.1, &mut output.queries);
    }
}

/// The tick being simulated.
#[derive(Clone, Copy, Debug)]
pub struct Time {
    /// Its number.
    pub tick: u64,
    /// Its length in seconds.
    pub step_seconds: f32,
}

impl Param for Time {
    type Item<'a> = Time;
    type State = Time;

    fn describe(_: &mut SystemDef) {}

    fn decode(input: &mut Input<'_>) -> Result<Time> {
        Ok(input.time)
    }

    fn make(state: &mut Time) -> Time {
        *state
    }

    fn encode(_: Time, _: &mut Output) {}
}

/// The system's own random stream: the only chance there is.
pub struct Random<'a>(&'a mut Rng);

impl Deref for Random<'_> {
    type Target = Rng;
    fn deref(&self) -> &Rng {
        self.0
    }
}

impl DerefMut for Random<'_> {
    fn deref_mut(&mut self) -> &mut Rng {
        self.0
    }
}

impl Param for Random<'_> {
    type Item<'a> = Random<'a>;
    type State = Rng;

    fn describe(def: &mut SystemDef) {
        def.random = true;
    }

    fn decode(input: &mut Input<'_>) -> Result<Rng> {
        Ok(input.random.take().expect("sent to a system that asks for it, once"))
    }

    fn make(state: &mut Rng) -> Random<'_> {
        Random(state)
    }

    fn encode(state: Rng, output: &mut Output) {
        output.random = Some(state);
    }
}

fn record(name: &str, fields: &[(&str, valkyrie_core::abi::Kind)]) -> RecordDef {
    RecordDef { name: name.to_string(), fields: fields.iter().map(|&(n, k)| (n.to_string(), k)).collect() }
}

fn decode_records<C: Component>(input: &mut Input<'_>) -> Result<Vec<C>> {
    let (count, bytes) = input.records.next().expect("one part for each list");
    let mut reader = Reader::new(bytes);
    let mut values = vec![C::default(); count];
    for (field, &(_, kind)) in C::FIELDS.iter().enumerate() {
        C::take_column(&mut values, field, reader.raw(count * kind.size())?);
    }
    Ok(values)
}

/// What happened this tick, such as [`crate::TriggerEvent`]s, in a fixed order.
pub struct Events<'a, E: Component>(&'a [E]);

impl<E: Component> Events<'_, E> {
    /// The events, oldest first.
    pub fn read(&self) -> &[E] {
        self.0
    }
}

impl<'a, E: Component> IntoIterator for Events<'a, E> {
    type Item = &'a E;
    type IntoIter = std::slice::Iter<'a, E>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<E: Component> Param for Events<'_, E> {
    type Item<'a> = Events<'a, E>;
    type State = Vec<E>;

    fn describe(def: &mut SystemDef) {
        def.records.push(record(E::NAME, E::FIELDS));
    }

    fn decode(input: &mut Input<'_>) -> Result<Vec<E>> {
        decode_records(input)
    }

    fn make(state: &mut Vec<E>) -> Events<'_, E> {
        Events(state)
    }

    fn encode(_: Vec<E>, _: &mut Output) {}
}

/// One named control as the engine sends it.
#[doc(hidden)]
#[valkyrie_game_derive::component(engine = "Action")]
pub struct Action {
    pub action: u64,
    pub value: f32,
    pub pressed: bool,
    pub released: bool,
}

/// The player's controls, by the names in the game's input file.
pub struct Actions<'a>(&'a [Action]);

impl Actions<'_> {
    fn find(&self, name: &str) -> Action {
        let wanted = hash_str(name);
        self.0.iter().find(|a| a.action == wanted).copied().unwrap_or_default()
    }

    /// How far it is pushed: 0 to 1 for a button or trigger, -1 to 1 for an axis; 0 for a
    /// control nobody has touched.
    pub fn value(&self, name: &str) -> f32 {
        self.find(name).value
    }

    /// True while it is pushed more than half way.
    pub fn down(&self, name: &str) -> bool {
        self.find(name).value.abs() > 0.5
    }

    /// True in the tick it was first held.
    pub fn pressed(&self, name: &str) -> bool {
        self.find(name).pressed
    }

    /// True in the tick it was let go.
    pub fn released(&self, name: &str) -> bool {
        self.find(name).released
    }
}

impl Param for Actions<'_> {
    type Item<'a> = Actions<'a>;
    type State = Vec<Action>;

    fn describe(def: &mut SystemDef) {
        def.records.push(record(Action::NAME, Action::FIELDS));
    }

    fn decode(input: &mut Input<'_>) -> Result<Vec<Action>> {
        decode_records(input)
    }

    fn make(state: &mut Vec<Action>) -> Actions<'_> {
        Actions(state)
    }

    fn encode(_: Vec<Action>, _: &mut Output) {}
}

/// One tuned value as the engine sends it.
#[doc(hidden)]
#[valkyrie_game_derive::component(engine = "Tunable")]
pub struct Tuned {
    pub name: u64,
    pub value: f64,
}

/// The numbers of the game's tuning file, as they are this tick.
pub struct Tuning<'a>(&'a [Tuned]);

impl Tuning<'_> {
    /// The value called `name`.
    ///
    /// # Panics
    ///
    /// When the tuning file has no such value: a game reading one that is not there is a
    /// mistake to be seen, not a number to be guessed.
    pub fn get(&self, name: &str) -> f32 {
        let wanted = hash_str(name);
        match self.0.iter().find(|t| t.name == wanted) {
            Some(tuned) => tuned.value as f32,
            None => panic!("there is no tuned value `{name}`: add it to the game's tuning file"),
        }
    }
}

impl Param for Tuning<'_> {
    type Item<'a> = Tuning<'a>;
    type State = Vec<Tuned>;

    fn describe(def: &mut SystemDef) {
        def.records.push(record(Tuned::NAME, Tuned::FIELDS));
    }

    fn decode(input: &mut Input<'_>) -> Result<Vec<Tuned>> {
        decode_records(input)
    }

    fn make(state: &mut Vec<Tuned>) -> Tuning<'_> {
        Tuning(state)
    }

    fn encode(_: Vec<Tuned>, _: &mut Output) {}
}

fn write_component<C: Component>(writer: &mut Writer, value: &C) {
    writer.str(C::NAME);
    writer.u32(C::FIELDS.len() as u32);
    for (field, &(name, kind)) in C::FIELDS.iter().enumerate() {
        writer.str(name);
        writer.kind(kind);
        let start = writer.0.len();
        writer.0.resize(start + kind.size(), 0);
        value.put(field, &mut writer.0[start..]);
    }
}

/// The components of a new entity: one, or a tuple of them.
pub trait Bundle {
    #[doc(hidden)]
    fn count(&self) -> u32;
    #[doc(hidden)]
    fn write(&self, writer: &mut Writer);
}

impl<C: Component> Bundle for C {
    fn count(&self) -> u32 {
        1
    }

    fn write(&self, writer: &mut Writer) {
        write_component(writer, self);
    }
}

macro_rules! bundles {
    ($($name:ident $index:tt),+) => {
        impl<$($name: Component),+> Bundle for ($($name,)+) {
            fn count(&self) -> u32 {
                [$($index),+].len() as u32
            }

            fn write(&self, writer: &mut Writer) {
                $(write_component(writer, &self.$index);)+
            }
        }
    };
}

bundles!(A 0);
bundles!(A 0, B 1);
bundles!(A 0, B 1, C 2);
bundles!(A 0, B 1, C 2, D 3);
bundles!(A 0, B 1, C 2, D 3, E 4);
bundles!(A 0, B 1, C 2, D 3, E 4, F 5);

#[doc(hidden)]
#[derive(Default)]
pub struct Queue {
    bytes: Writer,
    count: u32,
}

/// Creates, deletes and changes entities. It happens at the end of the tick.
pub struct Commands<'a>(&'a mut Queue);

impl Commands<'_> {
    fn begin(&mut self, what: u8) -> &mut Writer {
        self.0.count += 1;
        self.0.bytes.u8(what);
        &mut self.0.bytes
    }

    /// Creates an entity. Fields a view does not name keep their defaults.
    pub fn spawn(&mut self, bundle: impl Bundle) {
        let writer = self.begin(0);
        writer.u32(bundle.count());
        bundle.write(writer);
    }

    /// Deletes an entity.
    pub fn despawn(&mut self, id: StableId) {
        self.begin(1).u64(id.get());
    }

    /// Adds a component or replaces its value.
    pub fn insert<C: Component>(&mut self, id: StableId, value: C) {
        let writer = self.begin(2);
        writer.u64(id.get());
        write_component(writer, &value);
    }

    /// Takes a component away.
    pub fn remove<C: Component>(&mut self, id: StableId) {
        let writer = self.begin(3);
        writer.u64(id.get());
        writer.str(C::NAME);
    }
}

impl Param for Commands<'_> {
    type Item<'a> = Commands<'a>;
    type State = Queue;

    fn describe(_: &mut SystemDef) {}

    fn decode(_: &mut Input<'_>) -> Result<Queue> {
        Ok(Queue::default())
    }

    fn make(state: &mut Queue) -> Commands<'_> {
        Commands(state)
    }

    fn encode(state: Queue, output: &mut Output) {
        output.command_count += state.count;
        output.commands.raw(&state.bytes.0);
    }
}

/// Writes to the engine's log.
pub struct Log<'a>(&'a mut Queue);

impl Log<'_> {
    fn line(&mut self, level: u8, entity: Option<StableId>, message: &str) {
        self.0.count += 1;
        self.0.bytes.u8(level);
        self.0.bytes.u64(entity.map_or(0, StableId::get));
        self.0.bytes.str(message);
    }

    /// Something happened.
    pub fn info(&mut self, entity: Option<StableId>, message: impl AsRef<str>) {
        self.line(0, entity, message.as_ref());
    }

    /// Something looks wrong.
    pub fn warn(&mut self, entity: Option<StableId>, message: impl AsRef<str>) {
        self.line(1, entity, message.as_ref());
    }

    /// Something failed.
    pub fn error(&mut self, entity: Option<StableId>, message: impl AsRef<str>) {
        self.line(2, entity, message.as_ref());
    }
}

impl Param for Log<'_> {
    type Item<'a> = Log<'a>;
    type State = Queue;

    fn describe(_: &mut SystemDef) {}

    fn decode(_: &mut Input<'_>) -> Result<Queue> {
        Ok(Queue::default())
    }

    fn make(state: &mut Queue) -> Log<'_> {
        Log(state)
    }

    fn encode(state: Queue, output: &mut Output) {
        output.log_count += state.count;
        output.log.raw(&state.bytes.0);
    }
}

/// Draws lines and words into pictures and the window, to show what a system is thinking. Only
/// for show: nothing can read a drawing back. It is seen after the tick it was made in, until
/// the next one has run, or for longer with [`lasting`](Draw::lasting). Places are in m, colours
/// red, green and blue of 0 to 1.
pub struct Draw<'a>(&'a mut Queue);

impl Draw<'_> {
    fn put(&mut self, mark: Mark, colour: [f32; 3], ticks: u32) {
        self.0.count += 1;
        Drawing { mark, colour, ticks }.encode(&mut self.0.bytes);
    }

    /// Draws any mark, such as a [`Mark::Decal`] on a surface.
    pub fn mark(&mut self, mark: Mark, colour: [f32; 3]) {
        self.put(mark, colour, 1);
    }

    /// The same, for drawings that stay for this many ticks.
    pub fn lasting(&mut self, ticks: u32) -> Lasting<'_> {
        Lasting { draw: Draw(self.0), ticks }
    }

    /// A straight line between two places.
    pub fn line(&mut self, from: [f64; 3], to: [f64; 3], colour: [f32; 3]) {
        self.put(Mark::Line { from, to }, colour, 1);
    }

    /// The edges of a box: its middle, half its size and its turn as a quaternion.
    pub fn cuboid(&mut self, centre: [f64; 3], half: [f32; 3], turn: [f32; 4], colour: [f32; 3]) {
        self.put(Mark::Box { centre, half, turn }, colour, 1);
    }

    /// A ball of this radius in m.
    pub fn sphere(&mut self, centre: [f64; 3], radius: f32, colour: [f32; 3]) {
        self.put(Mark::Sphere { centre, radius }, colour, 1);
    }

    /// Words standing at a place.
    pub fn text(&mut self, at: [f64; 3], text: impl Into<String>, colour: [f32; 3]) {
        self.put(Mark::Text { at, text: text.into() }, colour, 1);
    }
}

/// Drawings that stay: what [`Draw::lasting`] gives.
pub struct Lasting<'a> {
    draw: Draw<'a>,
    ticks: u32,
}

impl Lasting<'_> {
    /// As [`Draw::mark`].
    pub fn mark(&mut self, mark: Mark, colour: [f32; 3]) {
        self.draw.put(mark, colour, self.ticks);
    }

    /// As [`Draw::line`].
    pub fn line(&mut self, from: [f64; 3], to: [f64; 3], colour: [f32; 3]) {
        self.draw.put(Mark::Line { from, to }, colour, self.ticks);
    }

    /// As [`Draw::cuboid`].
    pub fn cuboid(&mut self, centre: [f64; 3], half: [f32; 3], turn: [f32; 4], colour: [f32; 3]) {
        self.draw.put(Mark::Box { centre, half, turn }, colour, self.ticks);
    }

    /// As [`Draw::sphere`].
    pub fn sphere(&mut self, centre: [f64; 3], radius: f32, colour: [f32; 3]) {
        self.draw.put(Mark::Sphere { centre, radius }, colour, self.ticks);
    }

    /// As [`Draw::text`].
    pub fn text(&mut self, at: [f64; 3], text: impl Into<String>, colour: [f32; 3]) {
        self.draw.put(Mark::Text { at, text: text.into() }, colour, self.ticks);
    }
}

impl Param for Draw<'_> {
    type Item<'a> = Draw<'a>;
    type State = Queue;

    fn describe(_: &mut SystemDef) {}

    fn decode(_: &mut Input<'_>) -> Result<Queue> {
        Ok(Queue::default())
    }

    fn make(state: &mut Queue) -> Draw<'_> {
        Draw(state)
    }

    fn encode(state: Queue, output: &mut Output) {
        output.draw_count += state.count;
        output.draw.raw(&state.bytes.0);
    }
}

/// A function whose parameters are all [`Param`]s.
pub trait IntoRun<Marker> {
    #[doc(hidden)]
    fn describe(def: &mut SystemDef);
    #[doc(hidden)]
    fn call(self, def: &SystemDef, input: &[u8]) -> Result<Vec<u8>>;
}

macro_rules! into_run {
    ($($name:ident),*) => {
        impl<Func, $($name: Param + 'static),*> IntoRun<fn($($name),*)> for Func
        where
            for<'a> &'a mut Func: FnMut($($name),*) + FnMut($($name::Item<'_>),*),
        {
            #[allow(unused_variables)]
            fn describe(def: &mut SystemDef) {
                $($name::describe(def);)*
            }

            #[allow(non_snake_case, unused_variables, unused_mut)]
            fn call(mut self, def: &SystemDef, input: &[u8]) -> Result<Vec<u8>> {
                fn invoke<$($name),*>(mut function: impl FnMut($($name),*), $($name: $name),*) {
                    function($($name),*)
                }
                let mut input = Input::parse(def, input)?;
                let mut states = ($($name::decode(&mut input)?,)*);
                let mut output = Output::default();
                {
                    let ($($name,)*) = &mut states;
                    invoke(&mut self, $($name::make($name)),*);
                }
                let ($($name,)*) = states;
                $($name::encode($name, &mut output);)*
                Ok(output.finish())
            }
        }
    };
}

into_run!();
into_run!(A);
into_run!(A, B);
into_run!(A, B, C);
into_run!(A, B, C, D);
into_run!(A, B, C, D, E);
into_run!(A, B, C, D, E, F);
into_run!(A, B, C, D, E, F, G);
into_run!(A, B, C, D, E, F, G, H);

/// The parameters of a system function, without its name and order. For `#[system]`.
#[doc(hidden)]
pub fn describe<M, F: IntoRun<M>>(_: F) -> SystemDef {
    let mut def = SystemDef::default();
    F::describe(&mut def);
    def
}

/// Runs a system function on the bytes of one call. For `#[system]`.
#[doc(hidden)]
pub fn run<M, F: IntoRun<M>>(function: F, def: &SystemDef, input: &[u8]) -> Result<Vec<u8>> {
    function.call(def, input)
}

/// One system of a game. `#[system]` implements it for a type named like the function.
pub trait GameSystem: Sync {
    /// Its name, order and what it reads and writes.
    fn define(&self) -> SystemDef;
    /// Runs it on the bytes of one call and returns what it did.
    fn run(&self, input: &[u8]) -> Result<Vec<u8>>;
}

thread_local! {
    static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static PANIC: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static HOOKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What the module's exports do. Addresses are 32 bits, which is what a Wasm module has; the
/// exports exist for Wasm only.
#[doc(hidden)]
pub mod export {
    use super::*;

    fn place(bytes: &[u8]) -> u64 {
        (bytes.as_ptr() as usize as u64) << 32 | bytes.len() as u64
    }

    fn keep(bytes: Vec<u8>) -> u64 {
        OUTPUT.with_borrow_mut(|out| {
            *out = bytes;
            place(out)
        })
    }

    fn hook() {
        if !HOOKED.replace(true) {
            std::panic::set_hook(Box::new(|info| {
                PANIC.with_borrow_mut(|out| *out = info.to_string().into_bytes());
            }));
        }
    }

    pub fn buffer(len: u32) -> u32 {
        hook();
        BUFFER.with_borrow_mut(|buffer| {
            buffer.clear();
            buffer.resize(len as usize, 0);
            buffer.as_mut_ptr() as usize as u32
        })
    }

    pub fn manifest(game: &Game) -> u64 {
        hook();
        keep(game.manifest().encode())
    }

    pub fn call(game: &Game, system: u32, len: u32) -> u64 {
        hook();
        let system = game.systems.get(system as usize).expect("the engine asks only for systems that are listed");
        let output = BUFFER.with_borrow(|buffer| system.run(&buffer[..len as usize]));
        match output {
            Ok(bytes) => keep(bytes),
            Err(error) => panic!("{error}"),
        }
    }

    pub fn panicked() -> u64 {
        PANIC.with_borrow(|out| place(out))
    }
}
