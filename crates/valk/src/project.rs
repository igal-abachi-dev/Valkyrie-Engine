//! A game in a folder: Rust code that is built for Wasm, its scene and its data files.

use crate::game::Standard;
use serde_json::Value as Json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::SystemTime;
use valkyrie_control::Reload;
use valkyrie_core::Error;
use valkyrie_script::{Budget, Module, ScriptGame};

const TARGET: &str = "wasm32-unknown-unknown";
/// Lines kept of one compiler message.
const MOST_LINES: usize = 30;

fn failed(message: impl Into<String>, fix: &str) -> Error {
    Error::new("build.failed", message.into(), fix)
}

/// The compiler's messages, and the module it built, from `cargo build --message-format=json`.
fn read_output(stdout: &str) -> (Vec<String>, Option<PathBuf>) {
    let (mut errors, mut module) = (Vec::new(), None);
    for line in stdout.lines() {
        let Ok(json) = serde_json::from_str::<Json>(line) else { continue };
        match json["reason"].as_str() {
            Some("compiler-message") if json["message"]["level"] == "error" => {
                // Holds the file and line, such as `--> src/lib.rs:12:5`.
                let rendered = json["message"]["rendered"].as_str().unwrap_or_default();
                errors.push(rendered.lines().take(MOST_LINES).collect::<Vec<_>>().join("\n"));
            }
            Some("compiler-artifact") => {
                let files = json["filenames"].as_array().into_iter().flatten().filter_map(Json::as_str);
                module = files.filter(|f| f.ends_with(".wasm")).map(PathBuf::from).next().or(module);
            }
            _ => {}
        }
    }
    (errors, module)
}

/// Builds the game's code and reads its data files.
pub fn build(folder: &Path) -> Result<Reload, Vec<Error>> {
    let manifest = folder.join("Cargo.toml");
    if !manifest.is_file() {
        let message = format!("{} is not a game folder: it has no Cargo.toml", folder.display());
        return Err(vec![failed(message, "make one with `valk new DIR`")]);
    }
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let built = Command::new(cargo)
        .args(["build", "--release", "--target", TARGET, "--message-format=json", "--target-dir", "target"])
        .current_dir(folder)
        .output()
        .map_err(|e| vec![failed(format!("cargo cannot be run: {e}"), "install Rust, or put cargo on the PATH")])?;
    let (errors, module) = read_output(&String::from_utf8_lossy(&built.stdout));
    if !built.status.success() {
        let fix = "correct the source; the running game keeps its old code until it builds";
        if !errors.is_empty() {
            return Err(errors.into_iter().map(|e| failed(e, fix)).collect());
        }
        // Such as a mistake in Cargo.toml, or a missing target.
        let stderr = String::from_utf8_lossy(&built.stderr);
        let mut last: Vec<&str> = stderr.lines().rev().take(MOST_LINES).collect();
        last.reverse();
        return Err(vec![failed(last.join("\n"), "see the message; `rustup target add wasm32-unknown-unknown`")]);
    }
    let fix = "give the game `[lib] crate-type = [\"cdylib\"]` and a `game!` list";
    let path = module.ok_or_else(|| vec![failed("the build made no .wasm module", fix)])?;
    // The path in the message is relative when the target folder was given so.
    let path = folder.join(path);
    let bytes = std::fs::read(&path).map_err(|e| vec![failed(format!("{}: {e}", path.display()), fix)])?;
    let module = Arc::new(Module::load(&bytes, Budget::default()).map_err(|e| vec![e])?);
    let name = folder.canonicalize().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    let base = Arc::new(Standard { name: name.unwrap_or_else(|| "game".into()) });
    let input = data(folder, "input.json", "input.bad_file")?;
    let tuning = data(folder, "tuning.json", "tuning.bad_file")?;
    Ok(Reload { game: Arc::new(ScriptGame::new(base, module)), input, tuning })
}

/// A data file of the game, when it has it. One that is there and cannot be read is a mistake:
/// taken as missing, the game would lose its bindings or its tuned values without a word.
fn data(folder: &Path, name: &str, code: &'static str) -> Result<Option<String>, Vec<Error>> {
    match std::fs::read_to_string(folder.join(name)) {
        // Some editors start a UTF-8 file with a mark that JSON does not allow.
        Ok(text) => Ok(Some(text.trim_start_matches('\u{feff}').to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(vec![Error::new(code, format!("{name} cannot be read: {e}"), "save it as UTF-8")]),
    }
}

/// Path, time of writing and size of every file a build reads.
pub type Fingerprint = Vec<(PathBuf, Option<SystemTime>, u64)>;

/// What the files a build reads look like, to tell when one has changed.
pub fn fingerprint(folder: &Path) -> Fingerprint {
    fn add(path: PathBuf, out: &mut Fingerprint) {
        let Ok(about) = std::fs::metadata(&path) else { return };
        if about.is_dir() {
            for entry in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                add(entry.path(), out);
            }
        } else {
            out.push((path, about.modified().ok(), about.len()));
        }
    }
    let mut out = Vec::new();
    for name in ["Cargo.toml", "input.json", "tuning.json", "src"] {
        add(folder.join(name), &mut out);
    }
    out.sort();
    out
}

/// The files of a new game. `{name}` is its name, `{engine}` the path of the game library.
const FILES: [(&str, &str); 8] = [
    ("Cargo.toml", include_str!("../template/Cargo.toml.txt")),
    (".gitignore", include_str!("../template/gitignore.txt")),
    ("src/lib.rs", include_str!("../template/lib.rs.txt")),
    ("main.valk", include_str!("../template/main.valk")),
    ("input.json", include_str!("../template/input.json")),
    ("tuning.json", include_str!("../template/tuning.json")),
    ("test.json", include_str!("../template/test.json")),
    ("AGENTS.md", include_str!("../template/AGENTS.md")),
];

/// The game library as a new game's `Cargo.toml` names it: relative for a game inside the
/// engine's repository, so that the repository can be moved.
fn game_library(game: &Path) -> std::io::Result<String> {
    let engine = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize()?;
    let game = game.canonicalize()?;
    let library = match game.strip_prefix(&engine) {
        Ok(inside) => "../".repeat(inside.components().count()) + "crates/valkyrie-game",
        Err(_) => engine.join("crates/valkyrie-game").to_string_lossy().trim_start_matches(r"\\?\").to_string(),
    };
    Ok(library.replace('\\', "/"))
}

/// Writes a new game into `folder`, which must be new or empty.
pub fn create(folder: &Path) -> Result<Vec<&'static str>, Error> {
    let bad = |message: String, fix: &str| Error::new("api.bad_path", message, fix);
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let plain = name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if !plain || !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        let fix = "use lower-case letters, digits, `-` and `_`, starting with a letter";
        return Err(bad(format!("`{name}` cannot name a game"), fix));
    }
    if std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some()) {
        return Err(bad(format!("{} is not empty", folder.display()), "give a new folder"));
    }
    let io = |e: std::io::Error| bad(format!("{}: {e}", folder.display()), "check the path and try again");
    std::fs::create_dir_all(folder.join("src")).map_err(io)?;
    let library = game_library(folder).map_err(io)?;
    for (file, text) in FILES {
        // Git may hand the template out with either line ending.
        let text = text.replace("\r\n", "\n").replace("{name}", &name).replace("{engine}", &library);
        std::fs::write(folder.join(file), text).map_err(io)?;
    }
    Ok(FILES.iter().map(|f| f.0).collect())
}
