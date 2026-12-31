//! `cargo xtask`: set up, check and measure the engine.

mod bench;
mod check;
mod doctor;
mod hardware;
mod llvm;
mod physx;
mod tasks;
mod util;

const USAGE: &str = "\
usage: cargo xtask <command>
  setup                      fetch and build PhysX, once
  doctor                     check compilers, Windows SDK and graphics driver
  check                      format, lints, tests, licences, unsafe code, interfaces, backlog
  interface --accept         accept a changed public interface
  pictures --accept          accept changed pictures in tests/images, on a PC with a card
  bench [name] [--accept] [--force]
                             measure speed five times, on an idle PC
  tasks [NAME.. | --all | --self-test] [--model M]
                             give the agent tasks to fresh agents; this uses tokens";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["setup"] => physx::setup(),
        ["doctor"] => doctor::doctor(),
        ["check"] => check::all(),
        ["interface", "--accept"] => check::interface::accept(&util::root()),
        ["pictures", "--accept"] => accept_pictures(),
        ["bench", rest @ ..] => bench::bench(rest),
        ["tasks", rest @ ..] => tasks::tasks(rest),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(failure) = result {
        eprintln!("error: {failure}");
        std::process::exit(1);
    }
}

/// Writes the reference pictures anew. The check itself is a test, so `check` runs it.
fn accept_pictures() -> util::Result {
    let tests: [&[&str]; 2] = [
        &["-p", "valkyrie-engine", "--test", "references"],
        &["-p", "valk", "--test", "valk", "--", "the_looks_are_as_accepted"],
    ];
    for test in tests {
        let mut command = std::process::Command::new("cargo");
        command.current_dir(util::root()).args(["test", "-q"]).args(test);
        command.env("VALKYRIE_ACCEPT_PICTURES", "1");
        util::run(&mut command, "see the test's message")?;
    }
    Ok(())
}
