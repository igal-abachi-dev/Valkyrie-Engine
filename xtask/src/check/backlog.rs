//! `backlog.md` must stay consistent: unique IDs, dependencies that exist, no loops, and
//! nothing marked done before what it depends on.

use crate::util::{self, Failure, Result};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug)]
struct Entry {
    line: usize,
    status: String,
    needs: Vec<String>,
}

fn cells(line: &str) -> Vec<&str> {
    line.trim().trim_matches('|').split('|').map(str::trim).collect()
}

/// `M3-04.2, M3-05` as a list; `-` as an empty one.
fn ids(cell: &str) -> Vec<String> {
    cell.split(',').map(str::trim).filter(|s| !s.is_empty() && *s != "-" && *s != "none").map(String::from).collect()
}

/// Every epic, task and subtask by ID, and the problems found while reading.
fn parse(text: &str) -> (BTreeMap<String, Entry>, Vec<String>) {
    let mut entries: BTreeMap<String, Entry> = BTreeMap::new();
    let mut problems = Vec::new();
    let mut add = |id: &str, entry: Entry, problems: &mut Vec<String>| {
        if let Some(first) = entries.get(id) {
            problems.push(format!("line {}: {id} is already used at line {}", entry.line, first.line));
        } else {
            entries.insert(id.to_string(), entry);
        }
    };
    let mut task: Option<String> = None;
    for (number, line) in text.lines().enumerate() {
        let number = number + 1;
        if let Some(rest) = line.strip_prefix("### ") {
            task = rest.split_whitespace().next().map(String::from);
        } else if !line.starts_with('|') {
            continue;
        } else if line.starts_with("| **M") {
            // Epic overview: | **M0** Name | Goal | Priority | Needs | Tasks | Subtasks | Status |
            let c = cells(line);
            if c.len() == 7 {
                let id = c[0].trim_start_matches('*').split('*').next().unwrap_or_default();
                let entry = Entry { line: number, status: c[6].into(), needs: ids(c[3]) };
                add(id, entry, &mut problems);
            }
        } else if line.starts_with("| Story |") || line.starts_with("| Enabler |") {
            // Task: | Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
            let c = cells(line);
            match (&task, c.len()) {
                (Some(id), 8) => {
                    add(id, Entry { line: number, status: c[2].into(), needs: ids(c[5]) }, &mut problems);
                }
                _ => problems.push(format!("line {number}: this task table row cannot be read")),
            }
        } else if let Some(id) = cells(line).first().filter(|id| id.starts_with('M') && id.contains('.')) {
            // Subtask: | ID | What to do | Priority | Depends on | Status |
            let c = cells(line);
            if c.len() == 5 {
                add(id, Entry { line: number, status: c[4].into(), needs: ids(c[3]) }, &mut problems);
            } else {
                problems.push(format!("line {number}: {id} has {} columns instead of 5", c.len()));
            }
        }
    }
    (entries, problems)
}

const STATUSES: [&str; 6] = ["To do", "In progress", "In review", "Blocked", "Done", "Dropped"];

fn problems(text: &str) -> Vec<String> {
    let (entries, mut problems) = parse(text);
    let finished = |status: &str| status == "Done" || status.starts_with("Dropped");
    for (id, entry) in &entries {
        let at = entry.line;
        if !STATUSES.iter().any(|s| entry.status == *s || entry.status.starts_with(&format!("{s} ("))) {
            problems.push(format!("line {at}: {id} has the unknown status {:?}", entry.status));
        }
        for need in &entry.needs {
            match entries.get(need) {
                None => problems.push(format!("line {at}: {id} depends on {need}, which does not exist")),
                Some(other) if entry.status == "Done" && !finished(&other.status) => {
                    problems.push(format!("line {at}: {id} is Done but {need} is {:?}", other.status));
                }
                Some(_) => {}
            }
        }
        // A finished task has no open subtasks.
        if entry.status == "Done" && id.contains('-') && !id.contains('.') {
            let prefix = format!("{id}.");
            for (subtask, other) in entries.range(prefix.clone()..).take_while(|(k, _)| k.starts_with(&prefix)) {
                if !finished(&other.status) {
                    problems.push(format!("line {at}: {id} is Done but {subtask} is {:?}", other.status));
                }
            }
        }
    }
    // Loops: repeatedly remove entries whose dependencies are all removed.
    let mut left: BTreeMap<&str, &Entry> = entries.iter().map(|(k, v)| (k.as_str(), v)).collect();
    loop {
        let free: Vec<&str> = left
            .iter()
            .filter(|(_, e)| e.needs.iter().all(|n| !left.contains_key(n.as_str())))
            .map(|(k, _)| *k)
            .collect();
        if free.is_empty() {
            break;
        }
        for id in free {
            left.remove(id);
        }
    }
    if !left.is_empty() {
        let names: Vec<&str> = left.keys().copied().collect();
        problems.push(format!("dependencies form a loop among: {}", names.join(", ")));
    }
    problems
}

pub fn check(root: &Path) -> Result {
    let found = problems(&util::read(&root.join("backlog.md"))?.replace('\r', ""));
    if found.is_empty() {
        return Ok(());
    }
    Err(Failure::new(format!("backlog.md:\n  {}", found.join("\n  ")), "correct the table rows named above"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "\
| **M0** Workspace | Goal | Critical | none | 2 | 1 | To do |
### M0-01 First
| Enabler | Critical | Done | S | x | - | You | - |
| M0-01.1 | Do it | High | - | Done |
### M0-02 Second
| Story | High | To do | S | x | M0-01 | Automatic | - |
";

    #[test]
    fn a_consistent_backlog_passes() {
        assert_eq!(problems(GOOD), Vec::<String>::new());
    }

    #[test]
    fn each_mistake_is_reported() {
        let cases = [
            (GOOD.replace("M0-02 Second", "M0-01 Second"), "already used"),
            (GOOD.replace("| M0-01 |", "| M0-09 |"), "does not exist"),
            (GOOD.replace("| x | - | You |", "| x | M0-02 | You |"), "loop"),
            (
                GOOD.replace("| Story | High | To do |", "| Story | High | Done |")
                    .replace("Critical | Done |", "Critical | To do |"),
                "is Done but",
            ),
            (GOOD.replace("| High | - | Done |", "| High | - | To do |"), "is Done but M0-01.1"),
            (GOOD.replace("| High | - | Done |", "| High | - | Finished |"), "unknown status"),
        ];
        for (text, expected) in cases {
            let found = problems(&text);
            assert!(found.iter().any(|p| p.contains(expected)), "{expected}: {found:?}");
        }
    }
}
