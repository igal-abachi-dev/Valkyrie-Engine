//! A system is a function whose parameters say what it reads and writes.

use crate::commands::{CommandBuffer, Commands};
use crate::draw::DrawBuffer;
use crate::log::LogBuffer;
use crate::query::{PageView, Query, QueryData, QueryFilter, QueryPlan};
use crate::resource::{AnyResource, Events, Resource};
use crate::world::{Entities, World};
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use valkyrie_core::{Error, Result, Rng, ThreadPool, Tick};

/// One thing a system asks the World for.
pub(crate) enum Access {
    Query(QueryPlan),
    Resource {
        index: usize,
        write: bool,
    },
    Stream(String),
    /// The number a run-time system keeps, by its name.
    Memory(String),
    /// The whole World, for an exclusive system.
    Everything,
}

/// What [`Access`] turns into when the system runs.
pub(crate) enum Grant<'w> {
    Query(Vec<PageView<'w>>),
    Read(&'w dyn AnyResource),
    Write(&'w mut dyn AnyResource),
    Stream(&'w mut Rng),
    Memory(&'w mut u64),
}

/// Collects what one system asks for.
pub struct Setup<'a> {
    pub(crate) world: &'a mut World,
    pub(crate) name: &'a str,
    pub(crate) access: Vec<Access>,
    commands: bool,
    log: bool,
    draw: bool,
}

impl<'a> Setup<'a> {
    pub(crate) fn new(world: &'a mut World, name: &'a str) -> Self {
        Setup { world, name, access: Vec::new(), commands: false, log: false, draw: false }
    }

    /// Adds a query, unless it clashes with another of this system: two queries of one system
    /// are alive at the same time.
    pub(crate) fn add_query(&mut self, plan: QueryPlan) -> Result<()> {
        for other in &self.access {
            let Access::Query(other) = other else { continue };
            if plan.disjoint(other) {
                continue;
            }
            let clash = plan
                .touched()
                .find(|(c, write)| other.touched().any(|(o, other_write)| o == *c && (*write || other_write)));
            if let Some((component, _)) = clash {
                return Err(Error::new(
                    "ecs.aliasing_queries",
                    format!(
                        "two queries of system `{}` can reach the same `{}` and one writes it",
                        self.name,
                        self.world.registry.info(component).name
                    ),
                    "make the queries disjoint with With and Without, or merge them",
                ));
            }
        }
        self.access.push(Access::Query(plan));
        Ok(())
    }

    pub(crate) fn take_log(&mut self) -> Result<()> {
        if self.log {
            return Err(Error::new("ecs.two_logs", "a system has one log", "take Log once"));
        }
        self.log = true;
        Ok(())
    }

    pub(crate) fn take_draw(&mut self) -> Result<()> {
        if self.draw {
            return Err(Error::new("ecs.two_draws", "a system draws through one `Draw`", "take Draw once"));
        }
        self.draw = true;
        Ok(())
    }
}

/// What one system was given for one tick.
pub struct Given<'w> {
    grants: std::vec::IntoIter<Grant<'w>>,
    commands: Option<&'w mut CommandBuffer>,
    log: Option<&'w mut LogBuffer>,
    draw: Option<&'w mut DrawBuffer>,
    entities: &'w Entities,
    pool: &'w ThreadPool,
    pub(crate) time: Time,
    pub(crate) stamp: u64,
}

impl<'w> Given<'w> {
    pub(crate) fn new(
        grants: Vec<Grant<'w>>,
        commands: &'w mut CommandBuffer,
        log: &'w mut LogBuffer,
        draw: &'w mut DrawBuffer,
        entities: &'w Entities,
        pool: &'w ThreadPool,
        time: Time,
        stamp: u64,
    ) -> Self {
        let (commands, log, draw) = (Some(commands), Some(log), Some(draw));
        Given { grants: grants.into_iter(), commands, log, draw, entities, pool, time, stamp }
    }

    pub(crate) fn commands(&mut self) -> Commands<'w> {
        Commands::new(self.commands.take().expect("taken once, as setup checked"))
    }

    pub(crate) fn log(&mut self) -> &'w mut LogBuffer {
        self.log.take().expect("taken once, as setup checked")
    }

    pub(crate) fn draw(&mut self) -> &'w mut DrawBuffer {
        self.draw.take().expect("taken once, as setup checked")
    }

    pub(crate) fn grant(&mut self) -> Grant<'w> {
        self.grants.next().expect("one grant for each access")
    }
}

/// A type a system function may take: [`Query`], [`Res`], [`ResMut`], [`Commands`], [`Random`],
/// [`Time`], [`EventReader`] or [`EventWriter`].
pub trait SystemParam {
    #[doc(hidden)]
    type Item<'w>;
    #[doc(hidden)]
    fn setup(setup: &mut Setup<'_>) -> Result<()>;
    #[doc(hidden)]
    fn take<'w>(given: &mut Given<'w>) -> Self::Item<'w>;
}

impl<D: QueryData, F: QueryFilter> SystemParam for Query<'_, D, F> {
    type Item<'w> = Query<'w, D, F>;

    fn setup(setup: &mut Setup<'_>) -> Result<()> {
        let plan = QueryPlan::of::<D, F>(&mut setup.world.registry)?;
        setup.add_query(plan)
    }

    fn take<'w>(given: &mut Given<'w>) -> Self::Item<'w> {
        let Grant::Query(views) = given.grant() else { unreachable!("grants follow access") };
        Query::new(views, given.entities, given.pool, given.stamp)
    }
}

/// A resource to read.
pub struct Res<'w, R: Resource>(&'w R);

/// A resource to change.
pub struct ResMut<'w, R: Resource>(&'w mut R);

impl<R: Resource> Deref for Res<'_, R> {
    type Target = R;
    fn deref(&self) -> &R {
        self.0
    }
}

impl<R: Resource> Deref for ResMut<'_, R> {
    type Target = R;
    fn deref(&self) -> &R {
        self.0
    }
}

impl<R: Resource> DerefMut for ResMut<'_, R> {
    fn deref_mut(&mut self) -> &mut R {
        self.0
    }
}

pub(crate) fn want_resource<R: Resource>(setup: &mut Setup<'_>, write: bool) -> Result<()> {
    let index = setup.world.resource_index::<R>().ok_or_else(|| {
        Error::new(
            "ecs.missing_resource",
            format!("system `{}` needs the resource `{}`", setup.name, std::any::type_name::<R>()),
            "call world.insert_resource before building the schedule",
        )
    })?;
    let twice = setup
        .access
        .iter()
        .any(|a| matches!(a, Access::Resource { index: i, write: w } if *i == index && (*w || write)));
    if twice {
        return Err(Error::new(
            "ecs.aliasing_resource",
            format!("system `{}` takes `{}` twice and writes it", setup.name, R::NAME),
            "take each resource once",
        ));
    }
    setup.access.push(Access::Resource { index, write });
    Ok(())
}

impl<R: Resource> SystemParam for Res<'_, R> {
    type Item<'w> = Res<'w, R>;

    fn setup(setup: &mut Setup<'_>) -> Result<()> {
        want_resource::<R>(setup, false)
    }

    fn take<'w>(given: &mut Given<'w>) -> Self::Item<'w> {
        let resource: &'w dyn AnyResource = match given.grant() {
            Grant::Read(r) => r,
            Grant::Write(r) => r,
            _ => unreachable!("grants follow access"),
        };
        Res(resource.as_any().downcast_ref().expect("the resource of this index"))
    }
}

impl<R: Resource> SystemParam for ResMut<'_, R> {
    type Item<'w> = ResMut<'w, R>;

    fn setup(setup: &mut Setup<'_>) -> Result<()> {
        want_resource::<R>(setup, true)
    }

    fn take<'w>(given: &mut Given<'w>) -> Self::Item<'w> {
        let Grant::Write(resource) = given.grant() else { unreachable!("grants follow access") };
        ResMut(resource.as_any_mut().downcast_mut().expect("the resource of this index"))
    }
}

/// The events of one kind sent so far this tick.
pub struct EventReader<'w, E>(&'w Events<E>);

/// Sends events of one kind.
pub struct EventWriter<'w, E>(&'w mut Events<E>);

impl<E> EventReader<'_, E> {
    /// Oldest first, in the order of the schedule.
    pub fn read(&self) -> &[E] {
        self.0.read()
    }
}

impl<E> EventWriter<'_, E> {
    /// Adds an event.
    pub fn send(&mut self, event: E) {
        self.0.send(event);
    }
}

impl<E: Clone + Send + Sync + 'static> SystemParam for EventReader<'_, E> {
    type Item<'w> = EventReader<'w, E>;

    fn setup(setup: &mut Setup<'_>) -> Result<()> {
        want_resource::<Events<E>>(setup, false)
    }

    fn take<'w>(given: &mut Given<'w>) -> Self::Item<'w> {
        EventReader(Res::<Events<E>>::take(given).0)
    }
}

impl<E: Clone + Send + Sync + 'static> SystemParam for EventWriter<'_, E> {
    type Item<'w> = EventWriter<'w, E>;

    fn setup(setup: &mut Setup<'_>) -> Result<()> {
        want_resource::<Events<E>>(setup, true)
    }

    fn take<'w>(given: &mut Given<'w>) -> Self::Item<'w> {
        EventWriter(ResMut::<Events<E>>::take(given).0)
    }
}

/// The system's own random stream, named after it, so that no other system can change the
/// numbers it gets.
pub struct Random<'w>(&'w mut Rng);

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

impl SystemParam for Random<'_> {
    type Item<'w> = Random<'w>;

    fn setup(setup: &mut Setup<'_>) -> Result<()> {
        if setup.access.iter().any(|a| matches!(a, Access::Stream(_))) {
            return Err(Error::new("ecs.two_streams", "a system has one random stream", "take Random once"));
        }
        setup.world.stream(setup.name);
        setup.access.push(Access::Stream(setup.name.to_string()));
        Ok(())
    }

    fn take<'w>(given: &mut Given<'w>) -> Self::Item<'w> {
        let Grant::Stream(rng) = given.grant() else { unreachable!("grants follow access") };
        Random(rng)
    }
}

impl SystemParam for Commands<'_> {
    type Item<'w> = Commands<'w>;

    fn setup(setup: &mut Setup<'_>) -> Result<()> {
        if setup.commands {
            return Err(Error::new("ecs.two_commands", "a system has one command queue", "take Commands once"));
        }
        setup.commands = true;
        Ok(())
    }

    fn take<'w>(given: &mut Given<'w>) -> Self::Item<'w> {
        Commands::new(given.commands.take().expect("taken once, as setup checked"))
    }
}

/// The tick being simulated.
#[derive(Clone, Copy, Debug)]
pub struct Time {
    /// Its number.
    pub tick: Tick,
    /// Its length in seconds.
    pub step_seconds: f32,
}

impl SystemParam for Time {
    type Item<'w> = Time;

    fn setup(_: &mut Setup<'_>) -> Result<()> {
        Ok(())
    }

    fn take<'w>(given: &mut Given<'w>) -> Self::Item<'w> {
        given.time
    }
}

/// A system ready to run.
pub trait System: Send + Sync {
    #[doc(hidden)]
    fn setup(&mut self, setup: &mut Setup<'_>) -> Result<()>;
    #[doc(hidden)]
    fn run(&mut self, given: Given<'_>);
    #[doc(hidden)]
    fn memory_used(&self) -> Option<u64> {
        None
    }
}

/// Turns a function whose parameters are [`SystemParam`]s into a [`System`].
pub trait IntoSystem<Marker> {
    #[doc(hidden)]
    fn into_system(self) -> Box<dyn System>;
}

struct FunctionSystem<F, Marker> {
    function: F,
    marker: PhantomData<fn() -> Marker>,
}

macro_rules! function_system {
    ($($name:ident),*) => {
        impl<Func, $($name: SystemParam + 'static),*> System for FunctionSystem<Func, fn($($name),*)>
        where
            Func: Send + Sync + 'static,
            for<'a> &'a mut Func: FnMut($($name),*) + FnMut($($name::Item<'_>),*),
        {
            #[allow(unused_variables)]
            fn setup(&mut self, setup: &mut Setup<'_>) -> Result<()> {
                $($name::setup(setup)?;)*
                Ok(())
            }

            #[allow(non_snake_case, unused_variables, unused_mut)]
            fn run(&mut self, mut given: Given<'_>) {
                fn call<$($name),*>(mut function: impl FnMut($($name),*), $($name: $name),*) {
                    function($($name),*)
                }
                $(let $name = $name::take(&mut given);)*
                call(&mut self.function, $($name),*)
            }
        }

        impl<Func, $($name: SystemParam + 'static),*> IntoSystem<fn($($name),*)> for Func
        where
            Func: Send + Sync + 'static,
            for<'a> &'a mut Func: FnMut($($name),*) + FnMut($($name::Item<'_>),*),
        {
            fn into_system(self) -> Box<dyn System> {
                Box::new(FunctionSystem::<Func, fn($($name),*)> { function: self, marker: PhantomData })
            }
        }
    };
}

function_system!();
function_system!(A);
function_system!(A, B);
function_system!(A, B, C);
function_system!(A, B, C, D);
function_system!(A, B, C, D, E);
function_system!(A, B, C, D, E, F);
function_system!(A, B, C, D, E, F, G);
function_system!(A, B, C, D, E, F, G, H);
