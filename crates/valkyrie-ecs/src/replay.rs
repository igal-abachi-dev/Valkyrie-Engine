//! A recorded run: what it started from and the state hash after every tick. The same start
//! must give the same hashes on every run and any number of threads.
//!
//! Commands given during a run join the file with the command layer (milestone 2).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use valkyrie_core::{Error, Result, Rng};

const FIRST_LINE: &str = "valk-replay 1";

/// A recorded run.
///
/// ```
/// use valkyrie_ecs::Recording;
///
/// let mut run = Recording::new();
/// run.header.insert("scenario".into(), "doc".into());
/// run.hashes = vec![1, 2, 3];
/// let again = Recording::parse(&run.to_text())?;
/// assert_eq!(again, run);
/// assert_eq!(run.first_difference(&[1, 2, 4]), Some(3));
/// assert_eq!(run.first_difference(&[1, 2]), None, "a shorter run that agrees");
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Recording {
    /// What is needed to run it again, such as the scenario, its seed and size.
    pub header: BTreeMap<String, String>,
    /// The state hash after each tick, from tick 1.
    pub hashes: Vec<u64>,
}

impl Recording {
    /// An empty recording that names the random number generator.
    pub fn new() -> Self {
        let mut header = BTreeMap::new();
        header.insert("generator".into(), Rng::ALGORITHM.into());
        Recording { header, hashes: Vec::new() }
    }

    /// The first tick, from 1, at which `hashes` disagree with the recording. Only the ticks
    /// both have are compared.
    pub fn first_difference(&self, hashes: &[u64]) -> Option<usize> {
        self.hashes.iter().zip(hashes).position(|(a, b)| a != b).map(|i| i + 1)
    }

    /// The file's text.
    pub fn to_text(&self) -> String {
        let mut text = format!("{FIRST_LINE}\n");
        for (key, value) in &self.header {
            let _ = writeln!(text, "{key}: {value}");
        }
        text.push('\n');
        for hash in &self.hashes {
            let _ = writeln!(text, "{hash:016x}");
        }
        text
    }

    /// Reads a file written by [`Recording::to_text`].
    pub fn parse(text: &str) -> Result<Self> {
        let bad = |line: usize, what: &str| {
            Error::new("replay.damaged", what.to_string(), "record the run again").at("replay", line as u32)
        };
        let mut lines = text.lines().enumerate().map(|(i, l)| (i + 1, l));
        if lines.next().map(|l| l.1) != Some(FIRST_LINE) {
            return Err(bad(1, "not a replay file of version 1"));
        }
        let mut recording = Recording::default();
        for (number, line) in lines.by_ref() {
            if line.is_empty() {
                break;
            }
            let (key, value) = line.split_once(": ").ok_or_else(|| bad(number, "expected `key: value`"))?;
            recording.header.insert(key.into(), value.into());
        }
        for (number, line) in lines {
            let hash = u64::from_str_radix(line, 16).ok().filter(|_| line.len() == 16);
            recording.hashes.push(hash.ok_or_else(|| bad(number, "expected a hash of 16 hex digits"))?);
        }
        Ok(recording)
    }
}
