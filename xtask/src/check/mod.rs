//! `cargo xtask check`: the gate every change passes. All steps run even when one fails, so
//! that one run shows everything that is wrong.

pub mod backlog;
pub mod interface;
pub mod licences;
pub mod unsafe_code;

use crate::util::{self, Failure, Result};
use std::path::Path;
use std::process::Command;
use std::time::Instant;

/// A `cargo` command in `root`. It builds into its own folder, so that it never has to
/// replace the running `xtask.exe`.
fn cargo(root: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new("cargo");
    command.current_dir(root).args(arguments).env("CARGO_TARGET_DIR", root.join("target").join("check"));
    command
}

fn format(root: &Path) -> Result {
    util::output(&mut cargo(root, &["fmt", "--all", "--", "--check"]), "run `cargo fmt --all`").map(drop)
}

fn lints(root: &Path) -> Result {
    util::output(
        &mut cargo(root, &["clippy", "--workspace", "--all-targets", "--quiet", "--", "-D", "warnings"]),
        "fix what clippy names; `#[allow]` needs a comment that says why",
    )
    .map(drop)
}

/// Unit tests, integration tests and documentation examples.
fn tests(root: &Path) -> Result {
    let mut tests = cargo(root, &["test", "--workspace", "--quiet"]);
    // A check never writes the pictures it compares with, whatever the shell has set.
    tests.env_remove("VALKYRIE_ACCEPT_PICTURES");
    util::output(&mut tests, "fix the failing test").map(drop)
}

/// `valkyrie-core` and `valkyrie-game` are compiled into game code, so they must build for Wasm.
fn wasm(root: &Path) -> Result {
    for name in ["valkyrie-core", "valkyrie-game"] {
        if !root.join("crates").join(name).is_dir() {
            continue;
        }
        util::output(
            &mut cargo(root, &["build", "-p", name, "--target", "wasm32-unknown-unknown", "--quiet"]),
            "keep Windows calls and threads out of the Wasm build of the crates games use",
        )?;
    }
    Ok(())
}

type Step = (&'static str, fn(&Path) -> Result);

const STEPS: [Step; 8] = [
    ("backlog", backlog::check),
    ("unsafe code", unsafe_code::check),
    ("licences", licences::check),
    ("interface", interface::check),
    ("format", format),
    ("lints", lints),
    ("tests", tests),
    ("wasm", wasm),
];

pub fn all() -> Result {
    let root = util::root();
    let start = Instant::now();
    let mut failed = Vec::new();
    for (name, step) in STEPS {
        let at = Instant::now();
        match step(&root) {
            Ok(()) => println!("ok    {name} ({:.1} s)", at.elapsed().as_secs_f64()),
            Err(failure) => {
                println!("FAIL  {name} ({:.1} s)\n{failure}", at.elapsed().as_secs_f64());
                failed.push(name);
            }
        }
    }
    println!("{:.1} s in total", start.elapsed().as_secs_f64());
    if failed.is_empty() {
        return Ok(());
    }
    Err(Failure::new(format!("{} failed", failed.join(", ")), "see the messages above"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny crate of its own workspace, for steps that run cargo.
    fn project(name: &str, source: &str) -> std::path::PathBuf {
        let root = util::tests::folder(name);
        let manifest = "[package]\nname = \"probe\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[workspace]\n";
        util::write(&root.join("Cargo.toml"), manifest).unwrap();
        util::write(&root.join("src/lib.rs"), source).unwrap();
        root
    }

    #[test]
    fn badly_formatted_code_fails() {
        let failure = format(&project("format", "pub fn f( ) {  }\n")).unwrap_err();
        assert_eq!(failure.fix, "run `cargo fmt --all`");
    }

    #[test]
    fn code_that_does_not_build_for_wasm_fails() {
        let root = util::tests::folder("wasm");
        let workspace = "[workspace]\nresolver = \"3\"\nmembers = [\"crates/valkyrie-core\"]\n";
        util::write(&root.join("Cargo.toml"), workspace).unwrap();
        let package = "[package]\nname = \"valkyrie-core\"\nversion = \"0.0.0\"\nedition = \"2024\"\n";
        util::write(&root.join("crates/valkyrie-core/Cargo.toml"), package).unwrap();
        let source = "#[cfg(target_arch = \"wasm32\")]\ncompile_error!(\"not on wasm\");\n";
        util::write(&root.join("crates/valkyrie-core/src/lib.rs"), source).unwrap();
        assert!(wasm(&root).unwrap_err().what.contains("not on wasm"));
    }

    #[test]
    fn a_lint_warning_fails() {
        let failure = lints(&project("lints", "pub fn f(v: &Vec<u8>) -> bool {\n    v.len() == 0\n}\n")).unwrap_err();
        assert!(failure.what.contains("len"), "{failure}");
    }

    #[test]
    fn a_failing_test_fails() {
        let root = project("tests", "#[test]\nfn no() {\n    assert!(1 > 2);\n}\n");
        let failure = tests(&root).unwrap_err();
        assert!(failure.what.contains("test result: FAILED"), "{failure}");
    }
}

#[cfg(test)]
mod template {
    use crate::util;
    use std::process::Command;

    /// `docs/crate-template` must still make a crate that builds, passes its tests and has
    /// no lint warnings under the rules of this workspace.
    #[test]
    fn the_crate_template_works() {
        let root = util::root();
        let template = root.join("docs/crate-template");
        let copy = util::tests::folder("template");
        let manifest = util::read(&root.join("Cargo.toml")).unwrap();
        util::write(&copy.join("Cargo.toml"), &manifest.replace("\"crates/*\", \"xtask\"", "\"crates/*\"")).unwrap();
        for (from, to) in [
            ("Cargo.toml.template", "Cargo.toml"),
            ("src/lib.rs", "src/lib.rs"),
            ("tests/behaviour.rs", "tests/behaviour.rs"),
        ] {
            let text = util::read(&template.join(from)).unwrap();
            util::write(&copy.join("crates/valkyrie-example").join(to), &text).unwrap();
        }
        for arguments in [&["test", "--offline"][..], &["clippy", "--offline", "--all-targets", "--", "-D", "warnings"]]
        {
            let mut command = Command::new("cargo");
            command.current_dir(&copy).args(arguments);
            command.env("CARGO_TARGET_DIR", copy.join("target"));
            util::output(&mut command, "fix docs/crate-template").unwrap();
        }
    }
}
