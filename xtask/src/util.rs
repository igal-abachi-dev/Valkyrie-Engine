//! Small helpers: where things live, running programs and failures that say how to fix them.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A failed step: what went wrong and what to do about it.
#[derive(Debug)]
pub struct Failure {
    /// What went wrong, and where.
    pub what: String,
    /// What to do next.
    pub fix: String,
}

impl Failure {
    pub fn new(what: impl Into<String>, fix: impl Into<String>) -> Self {
        Failure { what: what.into(), fix: fix.into() }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}\n  fix: {}", self.what, self.fix)
    }
}

pub type Result<T = ()> = std::result::Result<T, Failure>;

/// The repository root: the folder above `xtask`.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask sits in the repository root").to_path_buf()
}

/// Where downloads and built libraries go: outside the repository, shared by all copies of it.
/// `VALKYRIE_CACHE` overrides `%LOCALAPPDATA%\valkyrie`.
pub fn cache_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("VALKYRIE_CACHE") {
        return Ok(dir.into());
    }
    match std::env::var_os("LOCALAPPDATA") {
        Some(dir) => Ok(PathBuf::from(dir).join("valkyrie")),
        None => Err(Failure::new("LOCALAPPDATA is not set", "set VALKYRIE_CACHE to a folder outside the repository")),
    }
}

/// A program that ships with Windows, by its full path, so that a same-named one on `PATH`
/// (such as the `tar` that comes with Git) is not used instead.
pub fn system32(program: &str) -> PathBuf {
    let windows = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    windows.join("System32").join(program)
}

/// Runs a program and returns what it printed. A program that cannot start or exits with an
/// error becomes a `Failure` that carries its last lines of output.
pub fn output(command: &mut Command, fix: &str) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let out = command.output().map_err(|e| Failure::new(format!("cannot run {name}: {e}"), fix))?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        return Ok(text);
    }
    let mut all = text;
    all.push_str(&String::from_utf8_lossy(&out.stderr));
    let lines: Vec<&str> = all.lines().collect();
    let tail = lines[lines.len().saturating_sub(30)..].join("\n");
    Err(Failure::new(format!("{name} failed ({}):\n{tail}", out.status), fix))
}

/// Runs a program with its output on the screen.
pub fn run(command: &mut Command, fix: &str) -> Result {
    let name = command.get_program().to_string_lossy().into_owned();
    let status = command.status().map_err(|e| Failure::new(format!("cannot run {name}: {e}"), fix))?;
    if status.success() { Ok(()) } else { Err(Failure::new(format!("{name} failed ({status})"), fix)) }
}

pub fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path)
        .map_err(|e| Failure::new(format!("cannot read {}: {e}", path.display()), "check that the file exists"))
}

pub fn write(path: &Path, text: &str) -> Result {
    let fail = |e: std::io::Error| Failure::new(format!("cannot write {}: {e}", path.display()), "check the folder");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    std::fs::write(path, text).map_err(fail)
}

/// Every file below `dir` for which `keep` says yes, sorted, so that results never depend on
/// the order the file system lists them in. `skip` prunes folders by name.
pub fn files_below(dir: &Path, skip: &dyn Fn(&str) -> bool, keep: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if path.is_dir() {
                if !skip(&name) {
                    folders.push(path);
                }
            } else if keep(&path) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// A path relative to `base`, with forward slashes, for messages and records.
pub fn relative(path: &Path, base: &Path) -> String {
    path.strip_prefix(base).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

/// SHA-256 of several strings, each ended so that they cannot run together, as hex.
pub fn digest<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
pub mod tests {
    use std::path::PathBuf;

    /// An empty folder for one test, outside the repository.
    pub fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("valkyrie-xtask-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
