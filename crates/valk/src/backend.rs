//! Where tool calls go: a session in this program, or one served over a local pipe.

use crate::game::{Playground, actions, questions};
use crate::project;
use serde_json::{Value as Json, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SyncSender};
use valkyrie_control::{Around, Caller, Rights, Session, call, error_json};
use valkyrie_core::Error;
use valkyrie_engine::{Game, SceneSource, Settings, pipe};

/// Every error of a failed call, as data.
pub type Failed = Vec<Json>;

fn failed(errors: &[Error]) -> Failed {
    errors.iter().map(error_json).collect()
}

/// Something tools can be called on.
pub trait Backend {
    /// Calls a tool. `progress(done, total)` returning false stops a long run.
    fn call(&mut self, tool: &str, args: &Json, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<Json, Failed>;
}

/// How a session of this program starts.
#[derive(Clone, Debug)]
pub struct Start {
    /// The game folder; the built-in playground without one.
    pub game: Option<PathBuf>,
    /// The scene to load.
    pub scene: Option<PathBuf>,
    /// The seed.
    pub seed: u64,
    /// Threads; 0 for all.
    pub threads: usize,
    /// Where tools may read and write files.
    pub folder: PathBuf,
    /// What callers may do.
    pub rights: Rights,
}

/// Starts a session: of the game folder, or of the playground.
pub fn session(start: &Start) -> Result<Session, Failed> {
    let built = start.game.as_deref().map(project::build).transpose().map_err(|e| failed(&e))?;
    // A game's own scene, unless another is asked for.
    let own = start.game.as_ref().map(|folder| folder.join("main.valk")).filter(|file| file.is_file());
    let path = start.scene.as_deref().or(own.as_deref());
    let scene = path.map(SceneSource::read).transpose().map_err(|e| failed(&[e]))?;
    let (game, input, tuning) = match built {
        Some(next) => (next.game, next.input, next.tuning),
        None => (Arc::new(Playground) as Arc<dyn Game>, None, None),
    };
    let settings = Settings { seed: start.seed, threads: start.threads, scene, input, tuning, ..Settings::default() };
    let mut session = Session::new(settings, game, actions()).map_err(|e| failed(&e))?;
    if let Some(folder) = start.game.clone() {
        session = session.with_builder(Arc::new(move || project::build(&folder)));
    }
    Ok(session.with_questions(questions()))
}

/// A session in this program.
pub struct Local {
    /// The session.
    pub session: Session,
    /// Who the calls come from.
    pub caller: Caller,
    /// Where tools may read and write files.
    pub folder: PathBuf,
}

impl Local {
    pub fn new(start: &Start, name: &str) -> Result<Self, Failed> {
        let caller = Caller { name: name.to_string(), rights: start.rights };
        Ok(Local { session: session(start)?, caller, folder: start.folder.clone() })
    }
}

fn run(
    session: &mut Session,
    caller: &Caller,
    folder: &Path,
    tool: &str,
    args: &Json,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<Json, Failed> {
    let mut around = Around { folder, progress };
    call(session, caller, tool, args, &mut around).map_err(|e| failed(&e))
}

impl Backend for Local {
    fn call(&mut self, tool: &str, args: &Json, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<Json, Failed> {
        run(&mut self.session, &self.caller, &self.folder, tool, args, progress)
    }
}

/// A session served by `valk serve`.
pub struct Remote {
    name: String,
    /// What this client keeps of the rights the server would give it.
    rights: Rights,
    pipe: BufReader<std::fs::File>,
}

fn lost(name: &str) -> Failed {
    let fix = "check that `valk serve` still runs";
    failed(&[Error::new("engine.no_session", format!("the session `{name}` closed the connection"), fix)])
}

impl Remote {
    pub fn connect(name: &str, rights: Rights) -> Result<Self, Failed> {
        let pipe = pipe::connect(name).map_err(|e| failed(&[e]))?;
        Ok(Remote { name: name.to_string(), rights, pipe: BufReader::new(pipe) })
    }
}

impl Backend for Remote {
    fn call(&mut self, tool: &str, args: &Json, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<Json, Failed> {
        let Rights { read, write, execute } = self.rights;
        let allow = json!([read, write, execute]);
        let request = format!("{}\n", json!({"tool": tool, "args": args, "allow": allow}));
        self.pipe.get_mut().write_all(request.as_bytes()).map_err(|_| lost(&self.name))?;
        loop {
            let mut line = String::new();
            if self.pipe.read_line(&mut line).map_err(|_| lost(&self.name))? == 0 {
                return Err(lost(&self.name));
            }
            let mut answer: Json = serde_json::from_str(&line).map_err(|_| lost(&self.name))?;
            if let Some([done, total]) = answer["progress"].as_array().map(Vec::as_slice) {
                if !progress(done.as_u64().unwrap_or(0), total.as_u64().unwrap_or(0)) {
                    // Closing the connection is how a run is cancelled.
                    let name = self.name.clone();
                    *self = Remote::connect(&name, self.rights)?;
                    return Ok(json!({"cancelled": true}));
                }
                continue;
            }
            if let Some(errors) = answer["errors"].as_array()
                && answer.get("ok").is_none()
            {
                return Err(errors.clone());
            }
            return Ok(answer["ok"].take());
        }
    }
}

struct Job {
    tool: String,
    args: Json,
    rights: Rights,
    reply: SyncSender<Json>,
}

/// The server's rights, less those the client gave up. A client can never gain one.
fn narrowed(server: Rights, allow: &Json) -> Rights {
    let keeps = |i: usize| allow[i].as_bool() != Some(false);
    Rights { read: server.read && keeps(0), write: server.write && keeps(1), execute: server.execute && keeps(2) }
}

/// The longest request line a connection may send.
const MOST_BYTES: u64 = 4 << 20;

fn connection(file: std::fs::File, jobs: mpsc::Sender<Job>) {
    let mut reader = BufReader::new(file);
    loop {
        let mut line = String::new();
        let read = std::io::Read::take(&mut reader, MOST_BYTES).read_line(&mut line);
        if !matches!(read, Ok(n) if n > 0 && line.ends_with('\n')) {
            return;
        }
        let request: Json = serde_json::from_str(&line).unwrap_or_default();
        let (reply, answers) = mpsc::sync_channel(1);
        let job = Job {
            tool: request["tool"].as_str().unwrap_or_default().to_string(),
            args: request.get("args").cloned().unwrap_or_else(|| json!({})),
            rights: narrowed(Rights::ALL, &request["allow"]),
            reply,
        };
        if jobs.send(job).is_err() {
            return;
        }
        for answer in answers {
            if reader.get_mut().write_all(format!("{answer}\n").as_bytes()).is_err() {
                return;
            }
        }
    }
}

/// Asks for a reload whenever the game's files change, and says how it went.
fn watch_folder(folder: &Path, mut seen: project::Fingerprint, jobs: &mpsc::Sender<Job>) {
    let pause = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
    loop {
        pause(200);
        let mut now = project::fingerprint(folder);
        if now == seen {
            continue;
        }
        // Until whoever is writing has finished.
        loop {
            pause(100);
            let again = project::fingerprint(folder);
            if again == now {
                break;
            }
            now = again;
        }
        seen = now;
        let started = std::time::Instant::now();
        let (reply, answers) = mpsc::sync_channel(1);
        let job = Job { tool: "reload".into(), args: json!({}), rights: Rights::ALL, reply };
        if jobs.send(job).is_err() {
            return;
        }
        for answer in answers {
            let took = started.elapsed().as_secs_f32();
            match answer["errors"].as_array() {
                Some(errors) => {
                    for error in errors {
                        eprintln!("{}", error["message"].as_str().unwrap_or_default());
                    }
                    eprintln!("not reloaded ({took:.1} s); the old code is still running");
                }
                None => eprintln!("{} ({took:.1} s)", answer["ok"]),
            }
        }
    }
}

/// Serves a session until the program is ended. Every program that connects is the same
/// caller, `local`: the pipe lets in only programs of this user.
pub fn serve(start: &Start, name: &str, watch: bool, ready: &mut dyn FnMut()) -> Result<(), Failed> {
    // Taken before the build, so that a change made while building is seen.
    let watched = start.game.clone().filter(|_| watch).map(|folder| (project::fingerprint(&folder), folder));
    let mut local = Local::new(start, "local")?;
    let mut listener = pipe::Listener::bind(name).map_err(|e| failed(&[e]))?;
    let (jobs, incoming): (mpsc::Sender<Job>, Receiver<Job>) = mpsc::channel();
    let listening = jobs.clone();
    std::thread::spawn(move || {
        loop {
            match listener.accept() {
                Ok(file) => {
                    let jobs = listening.clone();
                    std::thread::spawn(move || connection(file, jobs));
                }
                // One bad connection must not end the session and lose what it holds.
                Err(error) => {
                    eprintln!("{error}");
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }
    });
    if let Some((seen, folder)) = watched {
        let jobs = jobs.clone();
        std::thread::spawn(move || watch_folder(&folder, seen, &jobs));
    }
    ready();
    for job in incoming {
        let reply = job.reply.clone();
        let mut progress = |done: u64, total: u64| {
            // About a hundred times over a run.
            !done.is_multiple_of((total / 100).max(1)) || reply.send(json!({"progress": [done, total]})).is_ok()
        };
        let server = start.rights;
        let allow = json!([job.rights.read, job.rights.write, job.rights.execute]);
        local.caller.rights = narrowed(server, &allow);
        let answer = match local.call(&job.tool, &job.args, &mut progress) {
            Ok(answer) => json!({"ok": answer}),
            Err(errors) => json!({"errors": errors}),
        };
        // A caller that has gone has no use for its answer.
        let _ = job.reply.send(answer);
    }
    Ok(())
}
