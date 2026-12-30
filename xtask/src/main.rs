//! `cargo xtask`: set up, check and measure the engine.

mod llvm;
mod physx;
mod util;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["setup"] => physx::setup(),
        _ => {
            eprintln!("usage: cargo xtask setup");
            std::process::exit(2);
        }
    };
    if let Err(failure) = result {
        eprintln!("error: {failure}");
        std::process::exit(1);
    }
}
