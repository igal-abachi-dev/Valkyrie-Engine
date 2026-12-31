//! A running engine that several agents change at once: rights, limits, a queue, transactions,
//! undo, the journal, checkpoints, replay and branches.

use crate::command::{Action, Command, Question};
use crate::core::{Core, Step, try_all};
use crate::journal::{Journal, Mark, Op, Reload};
use crate::rules::{Failure, Rule};
use serde_json::{Map, Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;
use valkyrie_core::{Error, IdSource, Result, StableId};
use valkyrie_ecs::World;
use valkyrie_engine::{Engine, Game, SceneSource, Settings};
use valkyrie_scene::{Change, Path, describe};

/// What a caller may do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rights {
    /// Look at the World.
    pub read: bool,
    /// Change it.
    pub write: bool,
    /// Make it run.
    pub execute: bool,
}

impl Rights {
    /// Everything.
    pub const ALL: Rights = Rights { read: true, write: true, execute: true };
    /// Looking only.
    pub const READ: Rights = Rights { read: true, write: false, execute: false };
}

/// Who is asking. Whoever holds the connection says this, never the message.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Caller {
    /// Its name, in history and errors.
    pub name: String,
    /// What it may do.
    pub rights: Rights,
}

impl Caller {
    /// A caller with every right, such as the person at the terminal.
    pub fn local(name: &str) -> Self {
        Caller { name: name.to_string(), rights: Rights::ALL }
    }
}

/// The most one caller may send.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Limits {
    /// Commands waiting for the next tick.
    pub queued: usize,
    /// Bytes of one request's commands.
    pub bytes: usize,
    /// Commands per second.
    pub per_second: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { queued: 1_000, bytes: 1 << 20, per_second: 10_000 }
    }
}

/// What a request changed.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// The request number.
    pub request: u64,
    /// The tick before which it was applied.
    pub tick: u64,
    /// What changed.
    pub changes: Vec<Change>,
}

impl Outcome {
    /// The entities it created.
    pub fn spawned(&self) -> Vec<StableId> {
        self.changes.iter().filter_map(|c| if let Change::Add(Path(p), _) = c { Some(p[0]) } else { None }).collect()
    }

    /// The outcome as JSON, with at most `most` changes listed.
    pub fn to_json(&self, most: usize) -> Json {
        let changes: Vec<Json> = self.changes.iter().take(most).map(change_json).collect();
        // IDs are short, and whoever spawned needs them all.
        let spawned: Vec<String> = self.spawned().iter().take(1000).map(StableId::to_string).collect();
        let mut out = json!({
            "request": self.request,
            "tick": self.tick,
            "changed": self.changes.len(),
            "spawned": spawned,
            "changes": changes,
        });
        if self.changes.len() > most {
            out["cut"] = json!(format!("{} more changes; read the entities with get", self.changes.len() - most));
        }
        out
    }
}

pub(crate) fn change_json(change: &Change) -> Json {
    let said = |said: &Option<Option<valkyrie_scene::Raw>>| match said {
        None => Json::Null,
        Some(None) => Json::Bool(true),
        Some(Some(raw)) => crate::value::to_json(raw),
    };
    match change {
        Change::Add(Path(p), block) | Change::Remove(Path(p), block) => {
            let lines: Map<String, Json> =
                block.lines.iter().map(|(k, l)| (k.clone(), said(&Some(l.value.clone())))).collect();
            let what = if matches!(change, Change::Add(..)) { "added" } else { "removed" };
            json!({"id": p[0].to_string(), what: lines})
        }
        Change::Line { at: Path(p), key, before, after } => {
            json!({"id": p[0].to_string(), "field": key, "before": said(before), "after": said(after)})
        }
        Change::Version { .. } => Json::Null,
    }
}

/// The answer to a queued request.
#[derive(Clone, Debug)]
pub enum Answer {
    /// Applied.
    Done(Outcome),
    /// Not applied, and why.
    Refused {
        /// The request number.
        request: u64,
        /// Every error.
        errors: Vec<Error>,
    },
}

/// What running did.
#[derive(Clone, Debug)]
pub struct RunReport {
    /// Ticks run.
    pub ran: u64,
    /// The tick that runs next.
    pub tick: u64,
    /// The state hash now.
    pub hash: u64,
    /// Rules that broke; the run stops after the tick in which one does.
    pub failures: Vec<Failure>,
    /// True when the caller stopped it.
    pub cancelled: bool,
}

/// The first tick at which a replay differs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Difference {
    /// The tick.
    pub tick: u64,
    /// The parts of the state that differ, such as a component's name.
    pub parts: Vec<String>,
}

/// What a replay found.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReplayReport {
    /// Ticks compared.
    pub ticks: u64,
    /// The first difference, or none.
    pub difference: Option<Difference>,
}

/// What one branch came to.
#[derive(Clone, Debug)]
pub struct BranchResult {
    /// The tick it reached.
    pub tick: u64,
    /// Its state hash.
    pub hash: u64,
    /// Rules that broke.
    pub failures: Vec<Failure>,
    /// Why its commands were refused; it did not run then.
    pub errors: Vec<Error>,
}

struct Transaction {
    by: String,
    label: String,
    view: Core,
    /// The World when it began.
    base: World,
    /// The session's revision then.
    at: u64,
    commands: Vec<Command>,
}

/// The most checkpoints kept; the first is never dropped.
const CHECKPOINTS: usize = 128;
/// The most rule failures remembered.
const FAILURES: usize = 1_000;

/// Told (ticks done, ticks in all) while a long run goes; false stops it.
type Progress<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

fn go_on(progress: Progress<'_>, done: u64, total: u64) -> Result<()> {
    if progress(done, total) {
        Ok(())
    } else {
        Err(Error::new("api.cancelled", format!("stopped after {done} of {total} ticks"), "ask for fewer ticks"))
    }
}

/// Reads a game's code and data files anew, or says why they cannot be.
pub type Builder = Arc<dyn Fn() -> std::result::Result<Reload, Vec<Error>> + Send + Sync>;

/// A running engine and everything done to it.
///
/// ```
/// use valkyrie_control::{Caller, Command, Session};
/// use valkyrie_engine::{Empty, Settings};
/// use std::sync::Arc;
///
/// let mut session = Session::new(Settings::default(), Arc::new(Empty), Vec::new()).unwrap();
/// let me = Caller::local("me");
/// let spawn = Command::Spawn { id: None, components: Default::default() };
/// let done = session.submit(&me, "one entity", &[spawn]).unwrap();
/// session.advance(10, &mut |_, _| true)?;
/// assert_eq!(session.world().len(), done.spawned().len());
/// assert_eq!(session.verify(0)?.difference, None);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Session {
    pub(crate) core: Core,
    pub(crate) actions: Vec<Action>,
    pub(crate) questions: Vec<Question>,
    pub(crate) builder: Option<Builder>,
    game: Arc<dyn Game>,
    seed: u64,
    tick_rate: u32,
    scene: Option<SceneSource>,
    /// The binding and tuning files the session started with.
    files: (Option<String>, Option<String>),
    ops: Vec<(u64, Op)>,
    marks: Vec<Mark>,
    checkpoints: BTreeMap<u64, (Core, usize)>,
    every: u64,
    transactions: BTreeMap<u64, Transaction>,
    next_transaction: u64,
    queue: Vec<(u64, String, Vec<Command>)>,
    answers: Vec<(String, Answer)>,
    next_request: u64,
    limits: Limits,
    rates: BTreeMap<String, (Instant, u32)>,
    pub(crate) history: Vec<Arc<Step>>,
    pub(crate) watches: BTreeMap<(String, String), crate::observe::Watched>,
    pub(crate) failures: Vec<Failure>,
    pub(crate) failed: u64,
    /// Counts the steps that changed something, and says which step last wrote each field. An
    /// empty key stands for the whole entity.
    revision: u64,
    revisions: BTreeMap<StableId, BTreeMap<String, u64>>,
}

fn others(what: String) -> Error {
    Error::new("api.others_change", what, "ask them, or pass force: true")
}

fn denied(caller: &Caller, what: &str) -> Error {
    let fix = "connect with that right, or ask whoever started the session";
    Error::new("api.not_allowed", format!("`{}` may not {what}", caller.name), fix)
}

impl Session {
    /// Starts an engine for `game`. `actions` are what `call` commands can run.
    pub fn new(settings: Settings, game: Arc<dyn Game>, actions: Vec<Action>) -> std::result::Result<Self, Vec<Error>> {
        let (seed, tick_rate, scene) = (settings.seed, settings.tick_rate, settings.scene.clone());
        let files = (settings.input.clone(), settings.tuning.clone());
        let engine = Engine::start_all(settings, game.clone())?;
        // Its own stream of IDs: giving one out does not change the World.
        let ids = IdSource::new(seed ^ 0x636f_6e74_726f_6c00);
        let core = Core {
            engine,
            ids,
            undo: Vec::new(),
            redo: Vec::new(),
            rules: Vec::new(),
            memory: Default::default(),
            files: files.clone(),
            reported: Vec::new(),
        };
        let first = core.fork().map_err(|e| vec![e])?;
        Ok(Session {
            core,
            actions,
            questions: Vec::new(),
            builder: None,
            game,
            seed,
            tick_rate,
            scene,
            files,
            ops: Vec::new(),
            marks: Vec::new(),
            checkpoints: BTreeMap::from([(0, (first, 0))]),
            every: 60,
            transactions: BTreeMap::new(),
            next_transaction: 0,
            queue: Vec::new(),
            answers: Vec::new(),
            next_request: 0,
            limits: Limits::default(),
            rates: BTreeMap::new(),
            history: Vec::new(),
            watches: BTreeMap::new(),
            failures: Vec::new(),
            failed: 0,
            revision: 0,
            revisions: BTreeMap::new(),
        })
    }

    /// Sets how much each caller may send.
    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
    }

    /// Takes a checkpoint every `ticks` ticks from now on.
    pub fn set_checkpoint_every(&mut self, ticks: u64) {
        self.every = ticks.max(1);
    }

    /// The state.
    pub fn world(&self) -> &World {
        self.core.engine.world()
    }

    /// A picture of the state, now or as it was at a tick that has run, and the World it is of.
    /// Looking changes nothing that a replay or a hash sees.
    pub(crate) fn photograph<T>(
        &mut self,
        tick: Option<u64>,
        shot: &valkyrie_engine::Shot,
        read: impl FnOnce(&World, valkyrie_engine::Photo) -> T,
    ) -> Result<T> {
        if let Some(tick) = tick.filter(|&t| t != self.tick()) {
            // A copy rolled forward from a checkpoint; the running World is not touched.
            let (mut then, _) = self.rolled(tick)?;
            let photo = then.engine.capture(shot)?;
            return Ok(read(then.engine.world(), photo));
        }
        let photo = self.core.engine.capture(shot)?;
        Ok(read(self.core.engine.world(), photo))
    }

    /// What there is to draw, for a window. Looking changes nothing that a replay or a hash sees.
    pub(crate) fn picture_of(&mut self) -> Result<valkyrie_engine::Snapshot> {
        valkyrie_engine::snapshot(self.core.engine.world_mut())
    }

    /// The engine, for its schedule and its game.
    pub fn engine(&self) -> &Engine {
        &self.core.engine
    }

    /// The tick that runs next.
    pub fn tick(&self) -> u64 {
        self.core.tick_number()
    }

    /// The prefabs of the scene the session started from, for saving it again.
    pub(crate) fn prefabs(&self) -> Result<BTreeMap<String, valkyrie_scene::Document>> {
        let mut out = BTreeMap::new();
        for (name, text) in self.scene.iter().flat_map(|s| &s.prefabs) {
            if let Ok(document) = valkyrie_scene::Document::parse(&format!("{name}.valk"), text) {
                out.insert(name.clone(), document);
            }
        }
        Ok(out)
    }

    /// Adds what the game can be asked. A question with the name of a tool is never reached.
    ///
    /// ```
    /// use std::sync::Arc;
    /// use valkyrie_control::Session;
    /// use valkyrie_engine::{Empty, Settings};
    ///
    /// let session = Session::new(Settings::default(), Arc::new(Empty), Vec::new()).unwrap();
    /// assert!(session.with_questions(Vec::new()).questions().is_empty());
    /// ```
    #[must_use]
    pub fn with_questions(mut self, questions: Vec<Question>) -> Self {
        self.questions = questions;
        self
    }

    /// What the game can be asked.
    ///
    /// ```
    /// use std::sync::Arc;
    /// use valkyrie_control::Session;
    /// use valkyrie_engine::{Empty, Settings};
    ///
    /// let session = Session::new(Settings::default(), Arc::new(Empty), Vec::new()).unwrap();
    /// assert!(session.questions().is_empty());
    /// ```
    pub fn questions(&self) -> &[Question] {
        &self.questions
    }

    /// The actions of the game.
    pub fn actions(&self) -> &[Action] {
        &self.actions
    }

    /// The ticks a replay or a branch can start from without running from the beginning.
    pub fn checkpoints(&self) -> Vec<u64> {
        self.checkpoints.keys().copied().collect()
    }

    /// Checks rights and limits, and counts the commands.
    fn admit(&mut self, caller: &Caller, commands: &[Command]) -> Result<()> {
        if !caller.rights.write {
            return Err(denied(caller, "change the World"));
        }
        let bytes: usize = commands.iter().map(|c| c.to_json().to_string().len()).sum();
        if bytes > self.limits.bytes {
            let message = format!("{bytes} bytes of commands, over {}", self.limits.bytes);
            return Err(Error::new("api.too_large", message, "send them in smaller requests"));
        }
        let (start, count) = self.rates.entry(caller.name.clone()).or_insert((Instant::now(), 0));
        if start.elapsed().as_secs() >= 1 {
            (*start, *count) = (Instant::now(), 0);
        }
        let more = u32::try_from(commands.len()).unwrap_or(u32::MAX);
        *count = count.saturating_add(more);
        if *count > self.limits.per_second {
            let message = format!("more than {} commands in a second", self.limits.per_second);
            return Err(Error::new("api.too_fast", message, "wait, and send fewer"));
        }
        Ok(())
    }

    fn request(&mut self) -> u64 {
        self.next_request += 1;
        self.next_request
    }

    /// Carries out an op on the live state and keeps it in the journal and the history.
    fn play(&mut self, op: Op) -> std::result::Result<Arc<Step>, Vec<Error>> {
        let tick = self.tick();
        let ids = self.core.ids;
        let (step, commands) = self.core.play(&self.actions, &op)?;
        let op = match op {
            // What is journaled holds no actions and no missing IDs.
            Op::Apply { by, label, .. } => Op::Apply { by, label, commands },
            other => other,
        };
        self.ops.push((tick, op));
        self.keep_ids(ids);
        if !step.changes.is_empty() {
            self.revision += 1;
            for change in &step.changes {
                let written = match change {
                    Change::Add(Path(p), _) | Change::Remove(Path(p), _) => (p[0], String::new()),
                    Change::Line { at: Path(p), key, .. } => (p[0], key.clone()),
                    Change::Version { .. } => continue,
                };
                self.revisions.entry(written.0).or_default().insert(written.1, self.revision);
            }
            self.history.push(step.clone());
        }
        Ok(step)
    }

    /// Journals that IDs were handed out since `before`.
    fn keep_ids(&mut self, before: IdSource) {
        if self.core.ids != before {
            self.ops.push((self.tick(), Op::Ids(self.core.ids.state().1)));
        }
    }

    fn outcome(&mut self, step: &Step) -> Outcome {
        Outcome { request: self.request(), tick: step.tick, changes: step.changes.clone() }
    }

    /// Applies commands now, between two ticks, as one undo step: all or nothing.
    pub fn submit(
        &mut self,
        caller: &Caller,
        label: &str,
        commands: &[Command],
    ) -> std::result::Result<Outcome, Vec<Error>> {
        self.admit(caller, commands).map_err(|e| vec![e])?;
        let op = Op::Apply { by: caller.name.clone(), label: label.to_string(), commands: commands.to_vec() };
        let step = self.play(op)?;
        Ok(self.outcome(&step))
    }

    /// Accepts commands to be applied at the start of the next tick, in the order they arrive.
    /// Returns the request number; [`Session::answers`] tells what became of it.
    pub fn queue(&mut self, caller: &Caller, commands: Vec<Command>) -> Result<u64> {
        self.admit(caller, &commands)?;
        let waiting: usize = self.queue.iter().filter(|q| q.1 == caller.name).map(|q| q.2.len()).sum();
        if waiting + commands.len() > self.limits.queued {
            let message = format!("{} commands would wait, over {}", waiting + commands.len(), self.limits.queued);
            return Err(Error::new("api.queue_full", message, "wait for a tick"));
        }
        let request = self.request();
        self.queue.push((request, caller.name.clone(), commands));
        Ok(request)
    }

    /// Takes the answers to the caller's queued requests.
    pub fn answers(&mut self, caller: &Caller) -> Vec<Answer> {
        let (mine, rest) = std::mem::take(&mut self.answers).into_iter().partition(|a| a.0 == caller.name);
        self.answers = rest;
        Vec::into_iter(mine).map(|a: (String, Answer)| a.1).collect()
    }

    fn apply_queue(&mut self) {
        for (request, by, commands) in std::mem::take(&mut self.queue) {
            let op = Op::Apply { by: by.clone(), label: "queued".into(), commands };
            let answer = match self.play(op) {
                Ok(step) => Answer::Done(Outcome { request, tick: step.tick, changes: step.changes.clone() }),
                Err(errors) => Answer::Refused { request, errors },
            };
            self.answers.push((by, answer));
        }
    }

    /// Every error the commands would cause, and what they would change, without doing it.
    pub fn dry_run(&self, commands: &[Command]) -> (Vec<Change>, Vec<Error>) {
        let (done, errors) = try_all(self.world(), &mut { self.core.ids }, &self.actions, commands);
        (done.changes, errors)
    }

    /// As [`Session::dry_run`], against what a transaction sees.
    pub fn dry_run_in(
        &mut self,
        caller: &Caller,
        number: u64,
        commands: &[Command],
    ) -> Result<(Vec<Change>, Vec<Error>)> {
        let mut ids = self.core.ids;
        let actions = self.actions.clone();
        let world = self.transaction(caller, number)?.view.engine.world();
        let (done, errors) = try_all(world, &mut ids, &actions, commands);
        Ok((done.changes, errors))
    }

    /// Starts a transaction: a copy of the World that only this caller sees.
    pub fn begin(&mut self, caller: &Caller, label: &str) -> Result<u64> {
        if !caller.rights.write {
            return Err(denied(caller, "change the World"));
        }
        if self.transactions.values().filter(|t| t.by == caller.name).count() >= 8 {
            let fix = "commit or roll back one of them";
            return Err(Error::new("api.too_many_transactions", "8 transactions are open", fix));
        }
        self.next_transaction += 1;
        let transaction = Transaction {
            by: caller.name.clone(),
            label: label.to_string(),
            view: self.core.fork()?,
            base: self.world().fork(),
            at: self.revision,
            commands: Vec::new(),
        };
        self.transactions.insert(self.next_transaction, transaction);
        Ok(self.next_transaction)
    }

    fn transaction(&mut self, caller: &Caller, number: u64) -> Result<&mut Transaction> {
        self.transactions.get_mut(&number).filter(|t| t.by == caller.name).ok_or_else(|| {
            let fix = "start one with begin";
            Error::new("api.no_transaction", format!("you have no transaction {number}"), fix)
        })
    }

    /// The World as the transaction sees it.
    pub fn view(&mut self, caller: &Caller, number: u64) -> Result<&World> {
        Ok(self.transaction(caller, number)?.view.engine.world())
    }

    /// Adds commands to a transaction. Nothing outside it changes.
    pub fn stage(
        &mut self,
        caller: &Caller,
        number: u64,
        commands: &[Command],
    ) -> std::result::Result<Outcome, Vec<Error>> {
        self.admit(caller, commands).map_err(|e| vec![e])?;
        // IDs for new entities come from the session, so that commit creates the same ones.
        let mut ids = self.core.ids;
        let actions = self.actions.clone();
        let transaction = self.transaction(caller, number).map_err(|e| vec![e])?;
        let done = crate::core::batch(transaction.view.engine.world_mut(), &mut ids, &actions, commands)?;
        transaction.commands.extend(done.commands);
        let tick = transaction.view.tick_number();
        let before = std::mem::replace(&mut self.core.ids, ids);
        self.keep_ids(before);
        Ok(Outcome { request: self.request(), tick, changes: done.changes })
    }

    /// Fails when something the transaction writes has been written since it began, by a
    /// caller or by a system.
    fn conflicts(&self, transaction: &Transaction) -> Vec<Error> {
        let mut written: BTreeSet<(StableId, String)> = BTreeSet::new();
        for command in &transaction.commands {
            written.insert(match command {
                Command::Despawn { id } => (*id, String::new()),
                Command::Set { id, field, .. } => (*id, field.clone()),
                Command::Add { id, component, .. } | Command::Remove { id, component } => (*id, component.clone()),
                Command::Reparent { id, .. } => (*id, "Parent".into()),
                // Controls and tuned values are not read from the World first; the last push wins.
                Command::Spawn { .. } | Command::Call { .. } | Command::Input { .. } | Command::Tune { .. } => continue,
            });
        }
        let conflict = |id: StableId, message: String| {
            let fix = "roll back, read again and decide anew";
            Error::new("api.conflict", message, fix).with_entity(id)
        };
        let mut errors = Vec::new();
        for (id, what) in written {
            // Not there when it began: the transaction made it itself.
            let Ok(then) = describe(&transaction.base, id) else { continue };
            let Ok(now) = describe(self.world(), id) else {
                errors.push(conflict(id, format!("{id} is gone since it was read")));
                continue;
            };
            let covers =
                |key: &str| what.is_empty() || key == what || key.split_once('.').is_some_and(|(c, _)| c == what);
            let part = |block: &valkyrie_scene::Block| -> BTreeMap<String, Option<valkyrie_scene::Raw>> {
                let lines = block.lines.iter().filter(|(k, _)| covers(k));
                lines.map(|(k, l)| (k.clone(), l.value.clone())).collect()
            };
            let (then, now) = (part(&then), part(&now));
            let newer = |(key, at): (&String, &u64)| *at > transaction.at && (key.is_empty() || covers(key));
            let name = if what.is_empty() { "the entity".to_string() } else { format!("`{what}`") };
            if then != now {
                errors.push(conflict(id, format!("{name} of {id} has changed since it was read")));
            } else if self.revisions.get(&id).is_some_and(|fields| fields.iter().any(newer)) {
                errors.push(conflict(id, format!("{name} of {id} was written since it was read")));
            }
        }
        errors
    }

    /// Applies a transaction as one undo step. Refused, leaving the World untouched, when
    /// something it saw has changed; the transaction is gone either way.
    pub fn commit(&mut self, caller: &Caller, number: u64) -> std::result::Result<Outcome, Vec<Error>> {
        self.transaction(caller, number).map_err(|e| vec![e])?;
        let transaction = self.transactions.remove(&number).expect("found above");
        let errors = self.conflicts(&transaction);
        if !errors.is_empty() {
            return Err(errors);
        }
        let op = Op::Apply { by: transaction.by, label: transaction.label, commands: transaction.commands };
        let step = self.play(op)?;
        Ok(self.outcome(&step))
    }

    /// Throws a transaction away.
    pub fn rollback(&mut self, caller: &Caller, number: u64) -> Result<()> {
        self.transaction(caller, number)?;
        self.transactions.remove(&number);
        Ok(())
    }

    /// Takes back the newest change that was not taken back yet. Returns its label. Another
    /// caller's change is left alone unless `force` says otherwise.
    pub fn undo(&mut self, caller: &Caller, force: bool) -> std::result::Result<(String, Outcome), Vec<Error>> {
        self.turn(caller, force, Op::Undo { by: caller.name.clone() })
    }

    /// Makes the last undone change again. As with [`Session::undo`], another caller's change
    /// needs `force`.
    pub fn redo(&mut self, caller: &Caller, force: bool) -> std::result::Result<(String, Outcome), Vec<Error>> {
        self.turn(caller, force, Op::Redo { by: caller.name.clone() })
    }

    fn turn(&mut self, caller: &Caller, force: bool, op: Op) -> std::result::Result<(String, Outcome), Vec<Error>> {
        if !caller.rights.write {
            return Err(vec![denied(caller, "change the World")]);
        }
        let stack = if matches!(op, Op::Undo { .. }) { &self.core.undo } else { &self.core.redo };
        if let Some(step) = stack.last().filter(|step| !force && step.by != caller.name) {
            return Err(vec![others(format!("the change `{}` is by `{}`", step.label, step.by))]);
        }
        let step = self.play(op)?;
        Ok((step.label.clone(), self.outcome(&step)))
    }

    /// Goes back to how it was at `tick`, with the commands given at that tick applied, and
    /// forgets what came after: the journal, the checkpoints and the history are cut there, and
    /// open transactions and waiting commands are dropped. Save the journal first to keep them.
    /// This is also how to go on after a tick has failed.
    ///
    /// Refused when another caller changed something after `tick`, unless `force` says
    /// otherwise.
    ///
    /// ```
    /// use std::sync::Arc;
    /// use valkyrie_control::{Caller, Session};
    /// use valkyrie_engine::{Empty, Settings};
    ///
    /// let mut session = Session::new(Settings::default(), Arc::new(Empty), Vec::new()).unwrap();
    /// session.advance(30, &mut |_, _| true)?;
    /// session.restore(&Caller::local("me"), 10, false).unwrap();
    /// assert_eq!(session.tick(), 10);
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn restore(&mut self, caller: &Caller, tick: u64, force: bool) -> std::result::Result<(), Vec<Error>> {
        if !caller.rights.write {
            return Err(vec![denied(caller, "change the World")]);
        }
        // Built beside the running state, so that a failure changes nothing.
        let (core, next) = self.rolled(tick).map_err(|e| vec![e])?;
        let another = self.history.iter().find(|step| step.tick > tick && step.by != caller.name);
        if let Some(step) = another.filter(|_| !force) {
            let what = format!("after tick {tick}, `{}` made the change `{}`", step.by, step.label);
            return Err(vec![others(what)]);
        }
        self.core = core;
        self.ops.truncate(next);
        self.marks.truncate(tick as usize);
        self.checkpoints.retain(|&at, _| at <= tick);
        self.history.retain(|step| step.tick <= tick);
        let failed = self.failures.len();
        self.failures.retain(|failure| failure.tick < tick);
        self.failed -= (failed - self.failures.len()) as u64;
        for (request, by, _) in std::mem::take(&mut self.queue) {
            let fix = "give the commands again if they are still wanted";
            let message = format!("the session was restored to tick {tick} before they were applied");
            let errors = vec![Error::new("api.restored", message, fix)];
            self.answers.push((by, Answer::Refused { request, errors }));
        }
        self.transactions.clear();
        self.watches.clear();
        self.revisions.clear();
        self.revision += 1;
        Ok(())
    }

    /// Changes the game's code and data files between two ticks, keeping the state, and
    /// returns what could not be carried over. The journal records the change, so that a
    /// replay makes it at the same tick.
    pub fn reload(&mut self, caller: &Caller, next: Reload) -> std::result::Result<Vec<String>, Vec<Error>> {
        if !caller.rights.write || !caller.rights.execute {
            return Err(vec![denied(caller, "change the game's code")]);
        }
        self.play(Op::Reload(next))?;
        Ok(std::mem::take(&mut self.core.reported))
    }

    /// Lets the `reload` tool work: `build` reads the game's code and data files anew.
    ///
    /// ```
    /// use std::sync::Arc;
    /// use valkyrie_control::{Reload, Session};
    /// use valkyrie_engine::{Empty, Settings};
    ///
    /// let session = Session::new(Settings::default(), Arc::new(Empty), Vec::new()).unwrap();
    /// let session = session.with_builder(Arc::new(|| Ok(Reload::code(Arc::new(Empty)))));
    /// ```
    #[must_use]
    pub fn with_builder(mut self, build: Builder) -> Self {
        self.builder = Some(build);
        self
    }

    /// What `reload` would change: nothing when the build and the files are the same.
    pub(crate) fn is_current(&self, next: &Reload) -> bool {
        next.game.name() == self.engine().game().name()
            && (&next.input, &next.tuning) == (&self.core.files.0, &self.core.files.1)
    }

    /// The labels that undo and redo would act on, newest first.
    pub fn undo_labels(&self) -> (Vec<&str>, Vec<&str>) {
        (
            self.core.undo.iter().rev().map(|s| s.label.as_str()).collect(),
            self.core.redo.iter().rev().map(|s| s.label.as_str()).collect(),
        )
    }

    /// Adds a rule, or replaces the one with its name.
    pub fn add_rule(&mut self, caller: &Caller, rule: Rule) -> Result<()> {
        if !caller.rights.write {
            return Err(denied(caller, "change the rules"));
        }
        self.play(Op::Rule(rule)).map(drop).map_err(|mut errors| errors.remove(0))
    }

    /// Removes a rule. An error when there is none of that name.
    pub fn remove_rule(&mut self, caller: &Caller, name: &str) -> Result<()> {
        if !caller.rights.write {
            return Err(denied(caller, "change the rules"));
        }
        if self.core.rules.iter().all(|r| r.name != name) {
            let fix = "list the rules with rules";
            return Err(Error::new("api.no_rule", format!("there is no rule `{name}`"), fix));
        }
        self.play(Op::Unrule(name.to_string())).map(drop).map_err(|mut errors| errors.remove(0))
    }

    /// The rules being checked.
    pub fn rules(&self) -> &[Rule] {
        &self.core.rules
    }

    /// Every rule failure so far.
    pub fn failures(&self) -> &[Failure] {
        &self.failures
    }

    /// Runs up to `ticks` ticks, applying queued commands before each. Stops after a tick in
    /// which a rule breaks, or when `progress(done, total)` says false.
    pub fn advance(&mut self, ticks: u64, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<RunReport> {
        let mut report = RunReport { ran: 0, tick: 0, hash: 0, failures: Vec::new(), cancelled: false };
        while report.ran < ticks {
            if !progress(report.ran, ticks) {
                report.cancelled = true;
                break;
            }
            self.apply_queue();
            let failures = self.core.tick()?;
            report.ran += 1;
            let world = self.core.engine.world();
            self.marks.push(Mark { hash: world.state_hash(), parts: world.state_parts() });
            let tick = self.tick();
            if tick.is_multiple_of(self.every) {
                // A copy starts without caches, so the running World drops its own too:
                // otherwise replaying from the copy would not repeat it.
                if self.core.engine.world_mut().drop_caches() {
                    self.ops.push((tick, Op::Rebuild));
                }
                self.keep(tick, self.core.fork()?, self.ops.len());
            }
            if !failures.is_empty() {
                // The state from which one more tick shows the failure again.
                let before = tick - 1;
                let (mut core, next) = self.rolled(before)?;
                // With a cache the run did not drop at that tick, a checkpoint there could
                // not repeat it; the earlier one is replayed from instead.
                if !core.engine.world_mut().drop_caches() {
                    self.keep(before, core, next);
                }
                self.failed += failures.len() as u64;
                self.failures.extend(failures.clone());
                self.failures.drain(..self.failures.len().saturating_sub(FAILURES));
                report.failures = failures;
                break;
            }
        }
        report.tick = self.tick();
        report.hash = self.world().state_hash();
        Ok(report)
    }

    /// Stores a checkpoint. `next` is the first op it has not had.
    fn keep(&mut self, tick: u64, core: Core, next: usize) {
        self.checkpoints.insert(tick, (core, next));
        while self.checkpoints.len() > CHECKPOINTS {
            let oldest = self.checkpoints.keys().copied().nth(1).expect("more than two");
            self.checkpoints.remove(&oldest);
        }
    }

    /// Applies the journal's ops of the core's current tick, from `next` on.
    fn catch_up(&self, core: &mut Core, ops: &[(u64, Op)], next: &mut usize) -> Result<()> {
        while let Some((tick, op)) = ops.get(*next)
            && *tick == core.tick_number()
        {
            core.play(&self.actions, op).map_err(|mut errors| errors.remove(0))?;
            *next += 1;
        }
        Ok(())
    }

    /// The nearest checkpoint at or before `tick`.
    fn before(&self, tick: u64) -> Result<(Core, usize)> {
        let (_, (core, next)) =
            self.checkpoints.range(..=tick).next_back().ok_or_else(|| {
                Error::new("api.no_checkpoint", "there is no checkpoint that early", "start from tick 0")
            })?;
        Ok((core.fork()?, *next))
    }

    /// The state at `tick` with that tick's commands applied, ready to run it.
    fn rolled(&self, tick: u64) -> Result<(Core, usize)> {
        if tick > self.tick() {
            let message = format!("tick {tick} has not run; the session is at {}", self.tick());
            return Err(Error::new("api.no_such_tick", message, "give a tick that has run"));
        }
        let (mut core, mut next) = self.before(tick)?;
        loop {
            self.catch_up(&mut core, &self.ops, &mut next)?;
            if core.tick_number() == tick {
                return Ok((core, next));
            }
            core.tick()?;
        }
    }

    /// Runs `core` through the recorded ticks and compares every hash.
    fn compare(
        &self,
        mut core: Core,
        mut next: usize,
        ops: &[(u64, Op)],
        marks: &[Mark],
        progress: Progress<'_>,
    ) -> Result<ReplayReport> {
        let mut ticks = 0;
        let total = marks.len() as u64 - core.tick_number().min(marks.len() as u64);
        while (core.tick_number() as usize) < marks.len() {
            go_on(progress, ticks, total)?;
            self.catch_up(&mut core, ops, &mut next)?;
            let tick = core.tick_number();
            core.tick()?;
            ticks += 1;
            let mark = &marks[tick as usize];
            let world = core.engine.world();
            if world.state_hash() != mark.hash {
                let now: BTreeMap<String, u64> = world.state_parts().into_iter().collect();
                let then: BTreeMap<String, u64> = mark.parts.iter().cloned().collect();
                let names: BTreeSet<&String> = now.keys().chain(then.keys()).collect();
                let parts = names.into_iter().filter(|n| now.get(*n) != then.get(*n)).cloned().collect();
                return Ok(ReplayReport { ticks, difference: Some(Difference { tick, parts }) });
            }
        }
        Ok(ReplayReport { ticks, difference: None })
    }

    /// Replays this session from the checkpoint at or before `from` and compares every tick.
    pub fn verify(&self, from: u64) -> Result<ReplayReport> {
        self.verify_with(from, &mut |_, _| true)
    }

    /// [`Session::verify`] that reports progress and can be stopped.
    pub fn verify_with(&self, from: u64, progress: Progress<'_>) -> Result<ReplayReport> {
        let (core, next) = self.before(from)?;
        self.compare(core, next, &self.ops, &self.marks, progress)
    }

    /// Everything needed to repeat this session.
    pub fn journal(&self) -> Journal {
        Journal {
            game: self.game.name().to_string(),
            seed: self.seed,
            tick_rate: self.tick_rate,
            scene: self.scene.clone(),
            input: self.files.0.clone(),
            tuning: self.files.1.clone(),
            ops: self.ops.clone(),
            marks: self.marks.clone(),
        }
    }

    /// Replays a journal from its start on a new engine and compares every tick.
    pub fn replay(&self, journal: &str) -> std::result::Result<ReplayReport, Vec<Error>> {
        self.replay_with(journal, &mut |_, _| true)
    }

    /// [`Session::replay`] that reports progress and can be stopped.
    pub fn replay_with(&self, journal: &str, progress: Progress<'_>) -> std::result::Result<ReplayReport, Vec<Error>> {
        let builds: Vec<Arc<dyn Game>> = self
            .ops
            .iter()
            .filter_map(|(_, op)| match op {
                Op::Reload(next) => Some(next.game.clone()),
                _ => None,
            })
            .collect();
        let journal = Journal::from_text(&builds, journal).map_err(|e| vec![e])?;
        if journal.game != self.game.name() {
            let message = format!("the journal is of the game `{}`, not `{}`", journal.game, self.game.name());
            let fix = "replay it with that game";
            return Err(vec![Error::new("api.other_game", message, fix)]);
        }
        let settings = Settings {
            seed: journal.seed,
            tick_rate: journal.tick_rate,
            threads: self.core.engine.threads(),
            scene: journal.scene.clone(),
            input: journal.input.clone(),
            tuning: journal.tuning.clone(),
            ..Settings::default()
        };
        let other = Session::new(settings, self.game.clone(), self.actions.clone())?;
        let (core, next) = other.before(0).map_err(|e| vec![e])?;
        other.compare(core, next, &journal.ops, &journal.marks, progress).map_err(|e| vec![e])
    }

    /// Forks one branch from tick `from` for each list of commands and runs each `ticks` ticks.
    /// The session itself does not change.
    pub fn branch(&self, from: u64, branches: &[Vec<Command>], ticks: u64) -> Result<Vec<BranchResult>> {
        self.branch_with(from, branches, ticks, &mut |_, _| true)
    }

    /// [`Session::branch`] that reports progress and can be stopped.
    pub fn branch_with(
        &self,
        from: u64,
        branches: &[Vec<Command>],
        ticks: u64,
        progress: Progress<'_>,
    ) -> Result<Vec<BranchResult>> {
        let total = ticks.saturating_mul(branches.len() as u64);
        let mut done = 0;
        let (mut start, _) = self.rolled(from)?;
        // A branch asks what would happen, so it is held to the rules of today.
        start.use_rules(&self.core.rules);
        let mut results = Vec::new();
        for commands in branches {
            let mut core = start.fork()?;
            let op = Op::Apply { by: "branch".into(), label: "branch".into(), commands: commands.clone() };
            let mut result = BranchResult { tick: from, hash: 0, failures: Vec::new(), errors: Vec::new() };
            match core.play(&self.actions, &op) {
                Ok(_) => {
                    for _ in 0..ticks {
                        go_on(progress, done, total)?;
                        done += 1;
                        result.failures = core.tick()?;
                        if !result.failures.is_empty() {
                            break;
                        }
                    }
                }
                Err(errors) => result.errors = errors,
            }
            result.tick = core.tick_number();
            result.hash = core.engine.world().state_hash();
            results.push(result);
        }
        Ok(results)
    }
}
