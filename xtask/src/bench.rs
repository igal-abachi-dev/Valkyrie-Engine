//! `cargo xtask bench`: run a benchmark five times, one at a time, on an idle PC, and compare
//! it with the last accepted result in `tests/bench/`.
//!
//! A benchmark is a program, or an ignored test of a library, that prints lines of the form
//! `BENCH <name> <unit> <value>`. Every value is a time or a size: lower is better.

use crate::hardware;
use crate::util::{self, Failure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// How many times each benchmark runs.
pub const RUNS: usize = 5;
/// Above these loads, in percent, the PC is not idle enough for numbers worth keeping.
const BUSY_PROCESSOR: f64 = 10.0;
const BUSY_GRAPHICS: f64 = 15.0;
/// The smallest spread assumed, as a part of the median: five runs can agree by chance.
const NOISE: f64 = 0.05;

/// One named benchmark.
struct Benchmark {
    name: &'static str,
    package: &'static str,
    /// The example to run, or the ignored test when `in_library`.
    example: &'static str,
    /// The benchmark is a test inside the library, for what only the crate itself can reach.
    in_library: bool,
    /// What its values may not pass.
    limits: &'static [Limit],
    /// Settings passed to the program, recorded with the result.
    arguments: &'static [&'static str],
    /// The seed of its random data.
    seed: u64,
}

/// A value whose name ends in `ends` may not be above `most`. Over a limit that `fails`, the
/// run is a failure; over one that does not, the person has to agree.
struct Limit {
    ends: &'static str,
    most: f64,
    fails: bool,
}

/// The two gates for graphics time and the one for its memory, at the default setting (M6-10).
const FRAME_LIMITS: [Limit; 3] = [
    Limit { ends: ".default.gpu", most: 13.0, fails: false },
    Limit { ends: ".default.gpu_p99", most: 16.6, fails: true },
    Limit { ends: "memory.used", most: 6144.0, fails: true },
];

const fn example(
    name: &'static str,
    package: &'static str,
    example: &'static str,
    arguments: &'static [&'static str],
) -> Benchmark {
    Benchmark { name, package, example, in_library: false, limits: &[], arguments, seed: 1 }
}

const BENCHMARKS: [Benchmark; 5] = [
    example("save", "valkyrie-save", "measure", &["--bench"]),
    example("workload", "valkyrie-ecs", "workload", &["--bench"]),
    example("vehicles", "valkyrie-vehicle", "traffic", &["--bench"]),
    example("pile", "valkyrie-physics", "pile", &["--bench"]),
    Benchmark {
        name: "frame",
        package: "valkyrie-render",
        example: "frame_speed",
        in_library: true,
        limits: &FRAME_LIMITS,
        arguments: &[],
        seed: 1,
    },
];

/// One measured value over the five runs.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Value {
    pub unit: String,
    pub median: f64,
    pub min: f64,
    pub max: f64,
    /// `max - min`: how much the same build differs from itself.
    pub spread: f64,
    pub runs: Vec<f64>,
}

/// Everything about one benchmark session, as written to disk.
#[derive(Serialize, Deserialize, Debug)]
pub struct Record {
    pub benchmark: String,
    pub commit: String,
    /// True when files differed from that commit.
    pub changed_files: bool,
    /// Seconds since 1970, UTC.
    pub unix_time: u64,
    pub settings: Vec<String>,
    pub seed: u64,
    pub versions: BTreeMap<String, String>,
    pub hardware: BTreeMap<String, String>,
    pub values: BTreeMap<String, Value>,
    pub warnings: Vec<String>,
}

/// The `BENCH` lines of one run.
pub fn parse(output: &str) -> Vec<(String, String, f64)> {
    output
        .lines()
        .filter_map(|line| {
            let mut words = line.strip_prefix("BENCH ")?.split_whitespace();
            let (name, unit, value) = (words.next()?, words.next()?, words.next()?);
            Some((name.to_string(), unit.to_string(), value.parse().ok()?))
        })
        .collect()
}

pub fn summarize(unit: &str, runs: &[f64]) -> Value {
    let mut sorted = runs.to_vec();
    sorted.sort_by(f64::total_cmp);
    let (min, max) = (sorted[0], sorted[sorted.len() - 1]);
    Value { unit: unit.into(), median: sorted[sorted.len() / 2], min, max, spread: max - min, runs: runs.to_vec() }
}

/// The values that are slower than the accepted median by more than the known spread (the
/// accepted spread, at least [`NOISE`] of the median), and accepted values that were not
/// measured. The new runs' own spread does not count: one slow run would hide the others.
pub fn regressions(accepted: &BTreeMap<String, Value>, now: &BTreeMap<String, Value>) -> Vec<String> {
    let mut found = Vec::new();
    for (name, old) in accepted {
        let Some(new) = now.get(name) else {
            found.push(format!("{name} was not measured"));
            continue;
        };
        let spread = old.spread.max(old.median * NOISE);
        if new.median > old.median + spread {
            found.push(format!(
                "{name}: {:.3} {} against an accepted {:.3} with a spread of {:.3}",
                new.median, new.unit, old.median, spread
            ));
        }
    }
    found
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Commit and whether the files differ from it. Reads only.
fn version_control() -> (String, bool) {
    let git = |args: &[&str]| util::output(Command::new("git").current_dir(util::root()).args(args), "").ok();
    let commit = git(&["rev-parse", "HEAD"]).map_or_else(|| "none".into(), |c| c.trim().to_string());
    let changed = git(&["--no-optional-locks", "status", "--porcelain"]).is_some_and(|s| !s.trim().is_empty());
    (commit, changed)
}

fn describe_hardware() -> Result<BTreeMap<String, String>> {
    let mut found = BTreeMap::new();
    found.insert("processor".into(), hardware::processor()?);
    found.insert("memory_gb".into(), hardware::memory_gb()?.to_string());
    found.insert("windows".into(), hardware::windows_version()?);
    let cards = hardware::cards()?;
    found.insert("graphics".into(), cards.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", "));
    found.insert("driver".into(), cards.iter().map(|c| c.driver.as_str()).collect::<Vec<_>>().join(", "));
    Ok(found)
}

/// Why the PC is too busy to measure on, if it is.
fn busy() -> Result<Option<String>> {
    let processor = hardware::processor_load()?;
    if processor > BUSY_PROCESSOR {
        return Ok(Some(format!("the processor is {processor:.0} % busy (limit {BUSY_PROCESSOR:.0} %)")));
    }
    match hardware::graphics_load() {
        Some(load) if load > BUSY_GRAPHICS => {
            Ok(Some(format!("the graphics card is {load:.0} % busy (limit {BUSY_GRAPHICS:.0} %)")))
        }
        _ => Ok(None),
    }
}

fn measure(benchmark: &Benchmark, force: bool) -> Result<Record> {
    let root = util::root();
    // Build before the idle check: compiling is exactly what must not run beside a measurement.
    let mut build = Command::new("cargo");
    if benchmark.in_library {
        build.current_dir(&root).args(["test", "--release", "--quiet", "-p", benchmark.package, "--lib", "--no-run"]);
    } else {
        build.current_dir(&root).args(["build", "--release", "--quiet", "-p", benchmark.package]);
        build.args(["--example", benchmark.example]);
    }
    util::run(&mut build, "fix the build")?;
    // Where that build put it: a stale program elsewhere must not be measured.
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| "target".into(), std::path::PathBuf::from);
    let program = root.join(target).join("release/examples").join(format!("{}.exe", benchmark.example));

    let mut warnings = Vec::new();
    // Give the build's last processes a moment to leave.
    std::thread::sleep(std::time::Duration::from_secs(5));
    if let Some(reason) = busy()? {
        if !force {
            return Err(Failure::new(
                format!("not measuring: {reason}"),
                "close builds, browsers and other agents, or pass --force to record a number with a warning",
            ));
        }
        warnings.push(format!("measured although {reason}"));
    }

    let scratch = std::env::temp_dir().join(format!("valkyrie-bench-{}", std::process::id()));
    let mut runs: BTreeMap<String, (String, Vec<f64>)> = BTreeMap::new();
    for run in 1..=RUNS {
        println!("run {run} of {RUNS}");
        let mut command = if benchmark.in_library {
            // Already built above, so cargo only starts it.
            let mut cargo = Command::new("cargo");
            cargo.current_dir(&root).args(["test", "--release", "--quiet", "-p", benchmark.package, "--lib", "--"]);
            cargo.args(["--ignored", "--nocapture", benchmark.example]);
            cargo
        } else {
            let mut command = Command::new(&program);
            command.arg(&scratch).args(benchmark.arguments);
            command
        };
        let out = util::output(&mut command, "the benchmark program failed")?;
        for (name, unit, value) in parse(&out) {
            runs.entry(name).or_insert_with(|| (unit, Vec::new())).1.push(value);
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    if runs.is_empty() || runs.values().any(|(_, v)| v.len() != RUNS) {
        return Err(Failure::new(
            format!("{} did not report every value in every run", benchmark.name),
            "print one `BENCH name unit value` line per value and run",
        ));
    }

    let (commit, changed_files) = version_control();
    let rustc = util::output(Command::new("rustc").current_dir(&root).arg("--version"), "")?;
    Ok(Record {
        benchmark: benchmark.name.into(),
        commit,
        changed_files,
        unix_time: now(),
        settings: benchmark.arguments.iter().map(|a| a.to_string()).collect(),
        seed: benchmark.seed,
        versions: BTreeMap::from([("rustc".into(), rustc.trim().to_string())]),
        hardware: describe_hardware()?,
        values: runs.into_iter().map(|(name, (unit, v))| (name, summarize(&unit, &v))).collect(),
        warnings,
    })
}

/// The values over a limit: those that fail, and those the person has to agree to.
fn over_limits(limits: &[Limit], values: &BTreeMap<String, Value>) -> (Vec<String>, Vec<String>) {
    let (mut failed, mut asked) = (Vec::new(), Vec::new());
    for limit in limits {
        for (name, v) in values.iter().filter(|(name, v)| name.ends_with(limit.ends) && v.median > limit.most) {
            let said = format!("{name} is {:.3} {}, over the limit of {}", v.median, v.unit, limit.most);
            if limit.fails { failed.push(said) } else { asked.push(said) }
        }
    }
    (failed, asked)
}

fn print(record: &Record) {
    let wide = record.values.keys().map(String::len).max().unwrap_or(0).max(28);
    println!("\n{:<wide$} {:>10} {:>10} {:>10}  unit", record.benchmark, "median", "min", "max");
    for (name, v) in &record.values {
        println!("{name:<wide$} {:>10.3} {:>10.3} {:>10.3}  {}", v.median, v.min, v.max, v.unit);
    }
    for warning in &record.warnings {
        println!("warning: {warning}");
    }
}

fn one(benchmark: &Benchmark, accept: bool, force: bool) -> Result {
    let record = measure(benchmark, force)?;
    print(&record);
    let json = serde_json::to_string_pretty(&record).expect("plain data") + "\n";
    let kept = util::cache_dir()?.join("bench-records").join(format!("{}-{}.json", benchmark.name, record.unix_time));
    util::write(&kept, &json)?;
    println!("record: {}", kept.display());

    let (failed, asked) = over_limits(benchmark.limits, &record.values);
    for value in &asked {
        println!("needs your approval: {value}");
    }
    if !failed.is_empty() {
        return Err(Failure::new(failed.join("; "), "make it faster or smaller; see the passes that grew"));
    }

    let accepted = util::root().join("tests/bench").join(format!("{}.json", benchmark.name));
    if accept {
        util::write(&accepted, &json)?;
        println!("accepted as {}", util::relative(&accepted, &util::root()));
        return Ok(());
    }
    if !accepted.is_file() {
        println!("nothing accepted yet; run with --accept to make this the reference");
        return Ok(());
    }
    let old: Record = serde_json::from_str(&util::read(&accepted)?)
        .map_err(|e| Failure::new(format!("{}: {e}", accepted.display()), "accept a new result with --accept"))?;
    if old.hardware.get("processor") != record.hardware.get("processor") {
        println!("not judged: the accepted result is from another processor ({:?})", old.hardware.get("processor"));
        return Ok(());
    }
    let slower = regressions(&old.values, &record.values);
    if slower.is_empty() {
        println!("no slower than the accepted result");
        return Ok(());
    }
    Err(Failure::new(
        format!("{} got slower:\n  {}", benchmark.name, slower.join("\n  ")),
        "find the cause; if the slowdown is wanted, ask first and then run with --accept",
    ))
}

pub fn bench(arguments: &[&str]) -> Result {
    let accept = arguments.contains(&"--accept");
    let force = arguments.contains(&"--force");
    let name = arguments.iter().find(|a| !a.starts_with("--"));
    let known: Vec<&str> = BENCHMARKS.iter().map(|b| b.name).collect();
    let chosen: Vec<&Benchmark> = BENCHMARKS.iter().filter(|b| name.is_none_or(|n| *n == b.name)).collect();
    if chosen.is_empty() {
        return Err(Failure::new(format!("unknown benchmark {name:?}"), format!("use one of: {}", known.join(", "))));
    }
    // Every benchmark runs even when an earlier one got slower.
    let failed: Vec<Failure> = chosen.into_iter().filter_map(|b| one(b, accept, force).err()).collect();
    match failed.into_iter().next() {
        None => Ok(()),
        Some(failure) => Err(failure),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(runs: &[f64]) -> BTreeMap<String, Value> {
        BTreeMap::from([("load".to_string(), summarize("ms", runs))])
    }

    #[test]
    fn reads_the_lines_of_a_run() {
        let out = "noise\nBENCH load ms 2.5\nBENCH size kb 228\nBENCH broken\n";
        assert_eq!(parse(out), [("load".into(), "ms".into(), 2.5), ("size".into(), "kb".into(), 228.0)]);
    }

    #[test]
    fn median_and_spread_of_five_runs() {
        let value = summarize("ms", &[5.0, 1.0, 3.0, 2.0, 4.0]);
        assert_eq!((value.median, value.min, value.max, value.spread), (3.0, 1.0, 5.0, 4.0));
    }

    #[test]
    fn a_limit_fails_or_asks_by_the_end_of_a_name() {
        let mut now = BTreeMap::new();
        for (name, value) in [
            ("day.default.gpu", 14.0),
            ("day.default.gpu_p99", 17.0),
            ("day.native.gpu_p99", 30.0),
            ("memory.used", 100.0),
        ] {
            now.insert(name.to_string(), summarize("ms", &[value; RUNS]));
        }
        let (failed, asked) = over_limits(&FRAME_LIMITS, &now);
        assert_eq!((failed.len(), asked.len()), (1, 1), "{failed:?} {asked:?}");
        assert!(failed[0].starts_with("day.default.gpu_p99") && asked[0].starts_with("day.default.gpu "));
    }

    #[test]
    fn only_a_slowdown_beyond_the_spread_fails() {
        let accepted = values(&[10.0, 10.5, 11.0, 10.2, 10.4]);
        assert!(regressions(&accepted, &values(&[11.0; 5])).is_empty(), "within the spread");
        assert!(regressions(&accepted, &values(&[8.0; 5])).is_empty(), "faster is fine");
        assert_eq!(regressions(&accepted, &values(&[30.4; 5])).len(), 1, "20 ms slower");
        assert_eq!(regressions(&accepted, &BTreeMap::new()), ["load was not measured"]);
        let noisy = values(&[30.0, 30.0, 30.0, 30.0, 60.0]);
        assert_eq!(regressions(&accepted, &noisy).len(), 1, "one wild run must not excuse the rest");
        let steady = values(&[10.0; 5]);
        assert!(regressions(&steady, &values(&[10.4; 5])).is_empty(), "within the assumed noise");
    }
}
