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
