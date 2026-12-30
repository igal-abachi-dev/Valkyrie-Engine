//! Every third-party crate needs an accepted licence, and nothing may point into the folder of
//! reference sources.

use crate::util::{self, Failure, Result};
use std::path::Path;
use std::process::Command;

/// Licences that allow us to publish the engine and to ship games made with it.
const ACCEPTED: [&str; 12] = [
    "0BSD",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "ISC",
    "MIT",
    "Unicode-3.0",
    "Unlicense",
    "Zlib",
];

/// Folders whose files are code or build settings. Documents may mention the reference
/// sources; these may not.
const CODE: [&str; 6] = ["crates", "xtask", "native", "shaders", "games", ".cargo"];

/// Evaluates a licence expression: `OR` needs one side, `AND` needs both. The old `/` form
/// means `OR`.
pub fn accepted(expression: &str) -> bool {
    let spaced = expression.replace('/', " OR ").replace('(', " ( ").replace(')', " ) ");
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let mut at = 0;
    let result = any(&words, &mut at);
    result && at == words.len()
}

fn any(words: &[&str], at: &mut usize) -> bool {
    let mut result = all(words, at);
    while words.get(*at) == Some(&"OR") {
        *at += 1;
        result |= all(words, at);
    }
    result
}

fn all(words: &[&str], at: &mut usize) -> bool {
    let mut result = one(words, at);
    while words.get(*at) == Some(&"AND") {
        *at += 1;
        result &= one(words, at);
    }
    result
}

fn one(words: &[&str], at: &mut usize) -> bool {
    let Some(&word) = words.get(*at) else { return false };
    *at += 1;
    if word == "(" {
        let result = any(words, at);
        let closed = words.get(*at) == Some(&")");
        *at += 1;
        return result && closed;
    }
    if words.get(*at) == Some(&"WITH") {
        let with = words.get(*at + 1).copied().unwrap_or_default();
        *at += 2;
        return ACCEPTED.contains(&format!("{word} WITH {with}").as_str());
    }
    ACCEPTED.contains(&word)
}

/// The crates in `cargo metadata` output whose licence is not accepted.
fn refused(metadata: &str) -> Result<Vec<String>> {
    let fix = "run `cargo metadata` by hand to see what is wrong";
    let json: serde_json::Value =
        serde_json::from_str(metadata).map_err(|e| Failure::new(format!("cargo metadata: {e}"), fix))?;
    let packages = json["packages"].as_array().ok_or_else(|| Failure::new("cargo metadata has no packages", fix))?;
    Ok(packages
        .iter()
        // Our own crates have no source.
        .filter(|p| !p["source"].is_null())
        .filter_map(|p| {
            let (name, version) = (p["name"].as_str()?, p["version"].as_str()?);
            let licence = p["license"].as_str().unwrap_or("none stated");
            (!accepted(licence)).then(|| format!("{name} {version}: {licence}"))
        })
        .collect())
}

/// Lines of code and settings that point into the reference sources.
fn pointers_into_references(root: &Path) -> Vec<String> {
    // Written in two halves so that this file does not point there itself.
    let folder = concat!("OS", "S");
    let marks = [format!("{folder}/"), format!("{folder}\\"), format!("\"{folder}\"")];
    let mut files = vec![root.join("Cargo.toml")];
    for code in CODE {
        files.extend(util::files_below(&root.join(code), &|folder| folder == "target", &|_| true));
    }
    let mut found = Vec::new();
    for file in files {
        // Binary files cannot name a path for the compiler to follow.
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        for (number, line) in text.lines().enumerate() {
            // The workspace has to name the folder to leave it out.
            if line.trim_start().starts_with("exclude") {
                continue;
            }
            if marks.iter().any(|m| line.contains(m.as_str())) {
                found.push(format!("{}:{}", util::relative(&file, root), number + 1));
            }
        }
    }
    found
}

pub fn check(root: &Path) -> Result {
    let metadata = util::output(
        Command::new("cargo").current_dir(root).args(["metadata", "--format-version", "1", "--locked"]),
        "run `cargo build` once so that Cargo.lock is current",
    )?;
    let refused = refused(&metadata)?;
    if !refused.is_empty() {
        return Err(Failure::new(
            format!("crates with a licence that is not accepted:\n  {}", refused.join("\n  ")),
            "use another crate, or ask before adding the licence to xtask/src/check/licences.rs",
        ));
    }
    let pointers = pointers_into_references(root);
    if !pointers.is_empty() {
        return Err(Failure::new(
            format!("code or settings that point into the reference sources:\n  {}", pointers.join("\n  ")),
            "remove the path; nothing from those folders may be built, copied or read by our code",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licence_expressions() {
        assert!(accepted("MIT OR Apache-2.0"));
        assert!(accepted("MIT/Apache-2.0"));
        assert!(accepted("(MIT OR Apache-2.0) AND Unicode-3.0"));
        assert!(accepted("Apache-2.0 WITH LLVM-exception OR GPL-2.0"));
        assert!(!accepted("GPL-3.0-only"));
        assert!(!accepted("MIT AND GPL-3.0-only"));
        assert!(!accepted("none stated"));
    }

    #[test]
    fn a_crate_with_another_licence_is_named() {
        let metadata = r#"{"packages":[
            {"name":"ours","version":"0.1.0","license":null,"source":null},
            {"name":"copyleft","version":"2.0.0","license":"GPL-3.0","source":"registry+x"},
            {"name":"fine","version":"1.0.0","license":"MIT","source":"registry+x"}]}"#;
        assert_eq!(refused(metadata).unwrap(), ["copyleft 2.0.0: GPL-3.0"]);
    }

    #[test]
    fn a_path_into_the_references_is_found() {
        let root = util::tests::folder("references");
        let line = format!("a = {{ path = \"../../{}/bevy\" }}", concat!("OS", "S"));
        util::write(&root.join("crates/x/Cargo.toml"), &line).unwrap();
        util::write(&root.join("Cargo.toml"), &format!("exclude = [\"{}\"]", concat!("OS", "S"))).unwrap();
        util::write(&root.join("README.md"), &line).unwrap();
        assert_eq!(pointers_into_references(&root), ["crates/x/Cargo.toml:1"]);
    }
}
