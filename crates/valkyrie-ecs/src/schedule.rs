//! The order systems run in. Two systems that touch the same data without a stated order are
//! an error before the first tick, never a matter of chance.

use crate::commands::CommandBuffer;
use crate::draw::DrawBuffer;
use crate::dynamic::{DynNode, DynSystem};
use crate::log::{LogBuffer, LogLine, Logs};
use crate::query::{QueryPlan, Request, distribute};
use crate::system::{Access, Given, Grant, IntoSystem, Setup, System, Time};
use crate::world::World;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::time::{Duration, Instant};
use valkyrie_core::{Error, Result, Tick};

struct Node {
    name: String,
    system: Box<dyn System>,
    before: Vec<String>,
    after: Vec<String>,
    access: Vec<Access>,
    commands: CommandBuffer,
    log: LogBuffer,
    draw: DrawBuffer,
    took: Duration,
    last_run: u64,
    /// Set for a system that gets the whole World; `system` then does nothing.
    exclusive: Option<Exclusive>,
}

type Exclusive = Box<dyn FnMut(&mut World) -> Result<()> + Send>;

/// The stamps one system's writes carry, for [`Schedule::wrote`].
struct Written {
    first: u64,
    last: u64,
    node: usize,
    commands: bool,
    tick: Tick,
}

/// How many such ranges are kept.
const HISTORY: usize = 8192;

/// States the order of the system just added.
pub struct SystemConfig<'a>(&'a mut Node);

impl SystemConfig<'_> {
    /// This system runs before the one with this name.
    pub fn before(self, name: &str) -> Self {
        self.0.before.push(name.to_string());
        self
    }

    /// This system runs after the one with this name.
    pub fn after(self, name: &str) -> Self {
        self.0.after.push(name.to_string());
        self
    }
}

/// The systems of one tick.
///
/// Systems that do not depend on each other run in parallel groups; with one thread the same
/// groups run in name order. What systems queue with `Commands` is applied after the last
/// group, in that same order.
///
/// ```
/// use valkyrie_ecs::{Component, Query, Schedule, World};
///
/// /// A number that counts.
/// #[derive(Component, Clone, Copy, Default)]
/// struct Count {
///     /// The count.
///     #[field(units = "1")]
///     value: u32,
/// }
///
/// fn add(mut query: Query<&mut Count>) {
///     query.for_each_page(|mut page| page.iter_mut().for_each(|c| c.value += 1));
/// }
///
/// fn double(mut query: Query<&mut Count>) {
///     query.for_each_page(|mut page| page.iter_mut().for_each(|c| c.value *= 2));
/// }
///
/// let mut world = World::new(1);
/// let it = world.spawn((Count { value: 1 },))?;
///
/// let mut unclear = Schedule::new();
/// unclear.add("add", add);
/// unclear.add("double", double);
/// assert_eq!(unclear.build(&mut world).unwrap_err().code(), "ecs.unordered_systems");
///
/// let mut clear = Schedule::new();
/// clear.add("add", add);
/// clear.add("double", double).after("add");
/// clear.run(&mut world)?;
/// assert_eq!(world.get::<Count>(it).unwrap().value, 4);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Default)]
pub struct Schedule {
    nodes: Vec<Node>,
    /// Indices into `nodes`, group by group; empty until built.
    groups: Vec<Vec<usize>>,
    /// The World the groups and accesses belong to.
    built_for: Option<u64>,
    history: VecDeque<Written>,
}

impl Schedule {
    /// A schedule with no system.
    pub fn new() -> Self {
        Schedule::default()
    }

    /// Adds a system under a name that is unique in this schedule. The name also names its
    /// random stream.
    pub fn add<Marker>(&mut self, name: &str, system: impl IntoSystem<Marker>) -> SystemConfig<'_> {
        self.built_for = None;
        self.nodes.push(Node {
            name: name.to_string(),
            system: system.into_system(),
            before: Vec::new(),
            after: Vec::new(),
            access: Vec::new(),
            commands: CommandBuffer::default(),
            log: Vec::new(),
            draw: DrawBuffer::default(),
            took: Duration::ZERO,
            last_run: 0,
            exclusive: None,
        });
        SystemConfig(self.nodes.last_mut().expect("just added"))
    }

    /// Adds a system that is described at run time, such as one from game code. It is ordered
    /// and run like any other.
    pub fn add_dynamic(&mut self, name: &str, system: impl DynSystem) -> SystemConfig<'_> {
        let config = self.add(name, || {});
        config.0.system = Box::new(DynNode::new(Box::new(system)));
        config
    }

    /// Takes out the systems for which `keep` says no, so that others can take their place.
    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.built_for = None;
        self.groups.clear();
        // What past writes were made by is told by position, which no longer holds.
        self.history.clear();
        self.nodes.retain(|n| keep(&n.name));
    }

    /// Adds a system that gets the whole World, for work that cannot be told apart into
    /// queries, such as a physics step. It runs alone, and like any two systems that share
    /// data, it and every other system that reads or writes something need a stated order.
    /// An error from it is returned by [`Schedule::run`] once the tick has finished.
    ///
    /// ```
    /// use valkyrie_ecs::{Schedule, World};
    ///
    /// let mut schedule = Schedule::new();
    /// schedule.add_exclusive("count", |world| {
    ///     let entities = world.len();
    ///     assert_eq!(entities, 0);
    ///     Ok(())
    /// });
    /// schedule.run(&mut World::new(1))?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn add_exclusive(
        &mut self,
        name: &str,
        system: impl FnMut(&mut World) -> Result<()> + Send + 'static,
    ) -> SystemConfig<'_> {
        let config = self.add(name, || {});
        config.0.exclusive = Some(Box::new(system));
        config
    }

    /// Checks names, cycles and unclear order, and works out the groups. [`Schedule::run`]
    /// calls it when needed; call it at startup to fail there.
    pub fn build(&mut self, world: &mut World) -> Result<()> {
        self.built_for = None;
        let mut index = BTreeMap::new();
        for (i, node) in self.nodes.iter().enumerate() {
            if index.insert(node.name.clone(), i).is_some() {
                return Err(Error::new(
                    "ecs.duplicate_system",
                    format!("two systems are called `{}`", node.name),
                    "give every system its own name",
                ));
            }
        }
        for node in &mut self.nodes {
            let mut setup = Setup::new(world, &node.name);
            node.system.setup(&mut setup)?;
            node.access = setup.access;
            if node.exclusive.is_some() {
                node.access.push(Access::Everything);
            }
            node.last_run = 0;
        }

        let n = self.nodes.len();
        let mut next: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
        for (i, node) in self.nodes.iter().enumerate() {
            for (other, first) in node.before.iter().map(|o| (o, true)).chain(node.after.iter().map(|o| (o, false))) {
                let &j = index.get(other).ok_or_else(|| {
                    let close = crate::component::nearest(other, index.keys().map(String::as_str));
                    Error::new(
                        "ecs.unknown_system",
                        format!("`{}` is ordered against `{other}`, which does not exist", node.name),
                        close.map_or_else(|| "add that system".into(), |c| format!("did you mean `{c}`?")),
                    )
                })?;
                if first {
                    next[i].insert(j);
                } else {
                    next[j].insert(i);
                }
            }
        }

        // Groups: a system is one group after the latest system it must follow.
        let mut waiting = vec![0usize; n];
        for targets in &next {
            targets.iter().for_each(|&j| waiting[j] += 1);
        }
        let mut groups = Vec::new();
        let mut ready: Vec<usize> = (0..n).filter(|&i| waiting[i] == 0).collect();
        let mut placed = 0;
        while !ready.is_empty() {
            ready.sort_by(|&a, &b| self.nodes[a].name.cmp(&self.nodes[b].name));
            placed += ready.len();
            let mut later = Vec::new();
            for &i in &ready {
                for &j in &next[i] {
                    waiting[j] -= 1;
                    if waiting[j] == 0 {
                        later.push(j);
                    }
                }
            }
            groups.push(std::mem::replace(&mut ready, later));
        }
        if placed < n {
            // A stuck system may only come after a loop. Walking back through stuck systems
            // must meet one twice, and what lies between is the loop itself.
            let name = |i: usize| self.nodes[i].name.as_str();
            let first = |found: &mut dyn Iterator<Item = usize>| found.min_by_key(|&i| name(i));
            let mut walk = Vec::new();
            let mut at = first(&mut (0..n).filter(|&i| waiting[i] > 0)).expect("a system is stuck");
            while !walk.contains(&at) {
                walk.push(at);
                at = first(&mut (0..n).filter(|&i| waiting[i] > 0 && next[i].contains(&at)))
                    .expect("a stuck system waits for a stuck one");
            }
            let start = walk.iter().position(|&i| i == at).unwrap_or(0);
            let mut looped: Vec<&str> = walk[start..].iter().map(|&i| name(i)).collect();
            looped.sort_unstable();
            return Err(Error::new(
                "ecs.order_cycle",
                format!("these systems must each run before another of them: {}", looped.join(", ")),
                "remove one of the before/after statements",
            ));
        }

        // Every pair that shares data needs a path between them.
        let mut after: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
        for group in groups.iter().rev() {
            for &i in group {
                let mut all = next[i].clone();
                for &j in &next[i] {
                    all.extend(after[j].iter().copied());
                }
                after[i] = all;
            }
        }
        let order: Vec<usize> = groups.iter().flatten().copied().collect();
        for (position, &a) in order.iter().enumerate() {
            for &b in &order[position + 1..] {
                if after[a].contains(&b) {
                    continue;
                }
                if let Some(what) = shared(&self.nodes[a].access, &self.nodes[b].access, world) {
                    let (a, b) = (&self.nodes[a].name, &self.nodes[b].name);
                    return Err(Error::new(
                        "ecs.unordered_systems",
                        format!("`{a}` and `{b}` both use {what} and at least one writes it, but no order is stated"),
                        format!("add .before(\"{b}\") to `{a}`, or .after(\"{b}\")"),
                    ));
                }
            }
        }
        // Events are gone when the next tick starts, so reading them first would see nothing.
        for (index, resource) in world.state.resources.iter().enumerate() {
            if !resource.lasts_one_tick() {
                continue;
            }
            let uses = |node: &Node, writes: bool| {
                node.access
                    .iter()
                    .any(|a| matches!(a, Access::Resource { index: i, write } if *i == index && *write == writes))
            };
            let writers: Vec<usize> = (0..n).filter(|&i| uses(&self.nodes[i], true)).collect();
            if writers.is_empty() {
                continue;
            }
            let deaf = (0..n).find(|&r| uses(&self.nodes[r], false) && writers.iter().all(|&w| after[r].contains(&w)));
            if let Some(reader) = deaf {
                let (reader, writer) = (&self.nodes[reader].name, &self.nodes[writers[0]].name);
                return Err(Error::new(
                    "ecs.event_read_before_sent",
                    format!("`{reader}` reads events that are only sent later in the tick, by `{writer}`"),
                    format!("put `{reader}` after `{writer}`; events last until the next tick starts"),
                ));
            }
        }
        self.groups = groups;
        self.built_for = Some(world.instance);
        Ok(())
    }

    /// Runs one tick: every system, then the queued commands, then the clock moves on.
    pub fn run(&mut self, world: &mut World) -> Result<()> {
        if self.built_for != Some(world.instance) {
            self.build(world)?;
        }
        // A restored snapshot may be older than a system's random stream or number.
        for node in &self.nodes {
            if node.access.iter().any(|a| matches!(a, Access::Stream(_))) {
                world.stream(&node.name);
            }
            if node.access.iter().any(|a| matches!(a, Access::Memory(_))) {
                world.keep_system_memory(&node.name);
            }
        }
        world.state.resources.iter_mut().for_each(|r| r.start_tick());
        let time = Time { tick: world.state.clock.tick(), step_seconds: world.state.clock.step_seconds() };
        let mut result = Ok(());
        for group in &self.groups {
            // A system with the whole World shares its group only with systems that use
            // nothing, so it can go after them.
            let (alone, beside): (Vec<usize>, Vec<usize>) =
                group.iter().partition(|&&i| self.nodes[i].exclusive.is_some());
            let first = world.stamp + 1;
            run_group(&mut self.nodes, &beside, world, time);
            for (s, &node) in beside.iter().enumerate() {
                let stamp = first + s as u64;
                self.history.push_back(Written { first: stamp, last: stamp, node, commands: false, tick: time.tick });
            }
            for node in alone {
                world.stamp += 1;
                let first = world.stamp;
                let one = &mut self.nodes[node];
                // Measured for reports; nothing is decided by it.
                let start = Instant::now();
                if let Some(system) = &mut one.exclusive {
                    result = result.and(system(world));
                }
                one.took = start.elapsed();
                one.last_run = first;
                self.history.push_back(Written { first, last: world.stamp, node, commands: false, tick: time.tick });
            }
        }
        for &i in self.groups.iter().flatten() {
            let first = world.stamp + 1;
            let node = &mut self.nodes[i];
            let applied = node.commands.apply(world, &node.name);
            result = result.and(applied);
            if world.stamp >= first {
                let last = world.stamp;
                self.history.push_back(Written { first, last, node: i, commands: true, tick: time.tick });
            }
            world.take_drawings(std::mem::take(&mut self.nodes[i].draw));
            for (level, entity, code, message) in std::mem::take(&mut self.nodes[i].log) {
                if world.resource::<Logs>().is_none() {
                    world.insert_resource(Logs::default());
                }
                let line = LogLine {
                    number: 0,
                    tick: time.tick,
                    level,
                    system: self.nodes[i].name.clone(),
                    entity,
                    code,
                    message,
                };
                world.resource_mut::<Logs>().expect("inserted above").push(line);
            }
        }
        let extra = self.history.len().saturating_sub(HISTORY);
        self.history.drain(..extra);
        world.state.clock.complete_tick();
        result
    }

    /// Where each system's change detection stands. Take it together with [`World::fork`] so
    /// that the fork can be run on as the original would.
    pub fn marks(&self) -> Vec<(String, u64)> {
        let mut marks: Vec<(String, u64)> = self.nodes.iter().map(|n| (n.name.clone(), n.last_run)).collect();
        marks.sort_unstable();
        marks
    }

    /// Prepares this schedule to continue `world`, a fork taken with these [`Schedule::marks`].
    pub fn resume(&mut self, world: &mut World, marks: &[(String, u64)]) -> Result<()> {
        self.build(world)?;
        for node in &mut self.nodes {
            node.last_run = marks.iter().find(|m| m.0 == node.name).map_or(0, |m| m.1);
        }
        Ok(())
    }

    /// How long each system took in the last tick, in name order. For reports only.
    pub fn timings(&self) -> Vec<(&str, Duration)> {
        let mut all: Vec<(&str, Duration)> = self.nodes.iter().map(|n| (n.name.as_str(), n.took)).collect();
        all.sort_unstable_by_key(|(name, _)| *name);
        all
    }

    /// The most memory of its own each system has used, in bytes, for the systems that have
    /// some, such as game code; in name order. For reports only.
    ///
    /// ```
    /// use valkyrie_ecs::Schedule;
    ///
    /// assert!(Schedule::new().system_memory().is_empty());
    /// ```
    pub fn system_memory(&self) -> Vec<(&str, u64)> {
        let used = |n: &Node| n.system.memory_used();
        let mut all: Vec<(&str, u64)> = self.nodes.iter().filter_map(|n| Some((n.name.as_str(), used(n)?))).collect();
        all.sort_unstable_by_key(|(name, _)| *name);
        all
    }

    /// The system whose write carries this stamp, when it was recent: its name, whether it
    /// wrote through its commands, and the tick.
    pub fn wrote(&self, stamp: u64) -> Option<(&str, bool, Tick)> {
        let found = self.history.iter().rev().find(|w| w.first <= stamp && stamp <= w.last)?;
        Some((self.nodes.get(found.node)?.name.as_str(), found.commands, found.tick))
    }

    /// The groups and what each system touches, as text. Build first.
    pub fn describe(&self, world: &World) -> String {
        let mut text = String::new();
        for (number, group) in self.groups.iter().enumerate() {
            let _ = writeln!(text, "group {}", number + 1);
            for &i in group {
                let node = &self.nodes[i];
                let (reads, writes) = names(&node.access, world);
                let _ = writeln!(text, "  {}: reads [{}], writes [{}]", node.name, reads.join(", "), writes.join(", "));
                for (word, others) in [("before", &node.before), ("after", &node.after)] {
                    if !others.is_empty() {
                        let _ = writeln!(text, "    {word} {}", others.join(", "));
                    }
                }
            }
        }
        text
    }

    /// The stated order as a Graphviz graph.
    pub fn to_dot(&self) -> String {
        let mut edges = BTreeSet::new();
        for node in &self.nodes {
            edges.extend(node.before.iter().map(|o| (node.name.clone(), o.clone())));
            edges.extend(node.after.iter().map(|o| (o.clone(), node.name.clone())));
        }
        let mut names: Vec<&str> = self.nodes.iter().map(|n| n.name.as_str()).collect();
        names.sort_unstable();
        let mut text = String::from("digraph schedule {\n");
        for name in names {
            let _ = writeln!(text, "  {name:?};");
        }
        for (from, to) in edges {
            let _ = writeln!(text, "  {from:?} -> {to:?};");
        }
        text + "}\n"
    }
}

fn names(access: &[Access], world: &World) -> (Vec<String>, Vec<String>) {
    let mut reads = BTreeSet::new();
    let mut writes = BTreeSet::new();
    for one in access {
        match one {
            Access::Query(plan) => {
                for (component, write) in plan.touched() {
                    let name = world.registry.info(component).name.to_string();
                    if write {
                        writes.insert(name)
                    } else {
                        reads.insert(name)
                    };
                }
            }
            Access::Resource { index, write } => {
                let name = world.state.resources[*index].name().to_string();
                if *write {
                    writes.insert(name)
                } else {
                    reads.insert(name)
                };
            }
            Access::Stream(name) => {
                writes.insert(format!("random:{name}"));
            }
            Access::Memory(name) => {
                writes.insert(format!("memory:{name}"));
            }
            Access::Everything => {
                writes.insert("everything".into());
            }
        }
    }
    (reads.into_iter().collect(), writes.into_iter().collect())
}

/// What both use and at least one writes.
fn shared(a: &[Access], b: &[Access], world: &World) -> Option<String> {
    let component = |x: &QueryPlan, y: &QueryPlan| {
        if x.disjoint(y) {
            return None;
        }
        x.touched().find(|(c, w)| y.touched().any(|(d, v)| d == *c && (*w || v))).map(|(c, _)| c)
    };
    for x in a {
        for y in b {
            match (x, y) {
                (Access::Everything, _) | (_, Access::Everything) => return Some("the whole World".into()),
                (Access::Query(x), Access::Query(y)) => {
                    if let Some(c) = component(x, y) {
                        return Some(format!("the component `{}`", world.registry.info(c).name));
                    }
                }
                (Access::Resource { index: i, write: w }, Access::Resource { index: j, write: v })
                    if i == j && (*w || *v) =>
                {
                    return Some(format!("the resource `{}`", world.state.resources[*i].name()));
                }
                _ => {}
            }
        }
    }
    None
}

/// Lends each system of a group its share of the World and runs them side by side.
fn run_group(nodes: &mut [Node], group: &[usize], world: &mut World, time: Time) {
    let first_stamp = world.stamp + 1;
    world.stamp += group.len() as u64;

    // The group's systems, in group order, borrowed all at once.
    let mut borrowed: BTreeMap<usize, &mut Node> =
        nodes.iter_mut().enumerate().filter(|(i, _)| group.contains(i)).collect();
    let mut systems: Vec<&mut Node> = group.iter().map(|i| borrowed.remove(i).expect("each once")).collect();

    let mut grants: Vec<Vec<Option<Grant<'_>>>> =
        systems.iter().map(|n| n.access.iter().map(|_| None).collect()).collect();

    // Component columns.
    let mut requests = Vec::new();
    let mut targets = Vec::new();
    for (s, node) in systems.iter().enumerate() {
        for (a, access) in node.access.iter().enumerate() {
            if let Access::Query(plan) = access {
                requests.push(Request { plan, since: node.last_run });
                targets.push((s, a));
            }
        }
    }
    let state = &mut world.state;
    for ((s, a), views) in targets.iter().zip(distribute(&mut state.tables, &requests)) {
        grants[*s][*a] = Some(Grant::Query(views));
    }

    // Resources: one writer, or any number of readers.
    for (index, resource) in state.resources.iter_mut().enumerate() {
        let mut askers: Vec<(usize, usize, bool)> = Vec::new();
        for (s, node) in systems.iter().enumerate() {
            for (a, access) in node.access.iter().enumerate() {
                match access {
                    Access::Resource { index: i, write } if *i == index => askers.push((s, a, *write)),
                    _ => {}
                }
            }
        }
        if let Some(&(s, a, _)) = askers.iter().find(|x| x.2) {
            grants[s][a] = Some(Grant::Write(&mut **resource));
        } else {
            let shared = &**resource;
            for (s, a, _) in askers {
                grants[s][a] = Some(Grant::Read(shared));
            }
        }
    }

    // Random streams: each belongs to one system.
    for (name, rng) in state.streams.iter_mut() {
        let asker = systems.iter().enumerate().find_map(|(s, node)| {
            node.access.iter().position(|x| matches!(x, Access::Stream(n) if n == name)).map(|a| (s, a))
        });
        if let Some((s, a)) = asker {
            grants[s][a] = Some(Grant::Stream(rng));
        }
    }

    // The numbers run-time systems keep: each belongs to one system, like a stream.
    for (name, number) in state.memories.iter_mut() {
        let asker = systems.iter().enumerate().find_map(|(s, node)| {
            node.access.iter().position(|x| matches!(x, Access::Memory(n) if n == name)).map(|a| (s, a))
        });
        if let Some((s, a)) = asker {
            grants[s][a] = Some(Grant::Memory(number));
        }
    }

    let entities = &state.entities;
    let pool = world.pool.get();
    let jobs: Vec<_> = systems
        .iter_mut()
        .zip(grants)
        .enumerate()
        .map(|(s, (node, grants))| {
            let stamp = first_stamp + s as u64;
            let grants = grants.into_iter().map(|g| g.expect("every access was granted")).collect();
            let given =
                Given::new(grants, &mut node.commands, &mut node.log, &mut node.draw, entities, pool, time, stamp);
            node.last_run = stamp;
            (&mut node.system, given, &mut node.took)
        })
        .collect();
    pool.for_each(jobs, |(system, given, took)| {
        // Measured for reports; nothing is decided by it.
        let start = Instant::now();
        system.run(given);
        *took = start.elapsed();
    });
}
