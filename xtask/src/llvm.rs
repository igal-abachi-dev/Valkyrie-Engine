//! Finds the pinned Clang. One version everywhere: another compiler can round differently.

use crate::util::{self, Failure, Result};
use std::path::PathBuf;
use std::process::Command;

/// The Clang that PhysX and our C++ layer are built with (`PLAN.md` section 2).
pub const VERSION: &str = "23.1.7";

/// The tools of one LLVM installation.
pub struct Llvm {
    pub clang_cl: PathBuf,
    pub llvm_lib: PathBuf,
    /// The first line of `clang --version`, recorded with everything it builds.
    pub banner: String,
}

/// Looks in `VALKYRIE_LLVM`, the cache, the spike tools, the usual install folder and `PATH`.
pub fn find() -> Result<Llvm> {
    let mut places = Vec::new();
    if let Some(dir) = std::env::var_os("VALKYRIE_LLVM") {
        places.push(PathBuf::from(dir).join("bin"));
    }
    places.push(util::cache_dir()?.join(format!("llvm-{VERSION}")).join("bin"));
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        // Where the spikes put it on the development PC.
        places.push(PathBuf::from(local).join("valkyrie-spikes").join(format!("llvm-{VERSION}")).join("bin"));
    }
    places.push(PathBuf::from(r"C:\Program Files\LLVM\bin"));
    if let Some(path) = std::env::var_os("PATH") {
        places.extend(std::env::split_paths(&path));
    }

    let mut others = Vec::new();
    for bin in places {
        let clang_cl = bin.join("clang-cl.exe");
        if !clang_cl.is_file() {
            continue;
        }
        let text = util::output(Command::new(&clang_cl).arg("--version"), "reinstall LLVM")?;
        let banner = text.lines().next().unwrap_or_default().to_string();
        if banner.split_whitespace().any(|word| word == VERSION) {
            return Ok(Llvm { clang_cl, llvm_lib: bin.join("llvm-lib.exe"), banner });
        }
        others.push(format!("{} is {banner:?}", bin.display()));
    }
    let found = if others.is_empty() { String::new() } else { format!(" (found instead: {})", others.join("; ")) };
    Err(Failure::new(
        format!("Clang {VERSION} was not found{found}"),
        format!(
            "install LLVM {VERSION} from https://github.com/llvm/llvm-project/releases, or set VALKYRIE_LLVM to the \
             folder that holds its `bin`"
        ),
    ))
}
