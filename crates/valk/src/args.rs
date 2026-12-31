//! The command line's words: positions, `--name value` and `--flag`.

use std::collections::BTreeMap;

/// Options that stand alone; every other option takes a value.
const FLAGS: [&str; 8] = ["json", "write", "dry-run", "install", "help", "full-screen", "no-vsync", "hidden"];
/// Every option there is.
const OPTIONS: [&str; 26] = [
    "game",
    "scene",
    "connect",
    "name",
    "folder",
    "allow",
    "ticks",
    "seconds",
    "seed",
    "threads",
    "commands",
    "rules",
    "branches",
    "at",
    "limit",
    "cursor",
    "with",
    "without",
    "where",
    "fields",
    "ids",
    "label",
    "path",
    "size",
    "journal",
    "render-scale",
];

#[derive(Default, Debug)]
pub struct Args {
    pub words: Vec<String>,
    options: BTreeMap<String, String>,
}

impl Args {
    pub fn parse(all: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut args = Args::default();
        let mut all = all.peekable();
        while let Some(word) = all.next() {
            let Some(name) = word.strip_prefix("--") else {
                args.words.push(word);
                continue;
            };
            if FLAGS.contains(&name) {
                args.options.insert(name.to_string(), String::new());
            } else if OPTIONS.contains(&name) {
                let value = all.next().ok_or_else(|| format!("--{name} needs a value"))?;
                args.options.insert(name.to_string(), value);
            } else {
                return Err(format!("there is no option --{name}"));
            }
        }
        Ok(args)
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.options.get(name).map(String::as_str)
    }

    pub fn flag(&self, name: &str) -> bool {
        self.options.contains_key(name)
    }

    pub fn number<T: std::str::FromStr>(&self, name: &str) -> Result<Option<T>, String> {
        let bad = |_| format!("--{name} needs a number");
        self.get(name).map(|v| v.parse().map_err(bad)).transpose()
    }

    pub fn word(&self, at: usize, what: &str) -> Result<&str, String> {
        self.words.get(at).map(String::as_str).ok_or_else(|| format!("give {what}"))
    }
}
