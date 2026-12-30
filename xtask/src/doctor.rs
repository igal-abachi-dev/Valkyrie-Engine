//! `cargo xtask doctor`: is everything here that the engine needs to build and run?

use crate::util::{self, Failure, Result};
use crate::{hardware, llvm, physx};
use std::path::PathBuf;
use std::process::Command;

/// Less than this on the drive of the repository or of the cache is too little to build.
const FREE_GB: u64 = 20;

fn rust() -> Result<String> {
    let fix = "install rustup from https://rustup.rs; rust-toolchain.toml then picks the version";
    let version = util::output(Command::new("rustc").current_dir(util::root()).arg("--version"), fix)?;
    let wanted = util::read(&util::root().join("rust-toolchain.toml"))?;
    let channel = wanted.lines().find_map(|l| l.strip_prefix("channel = ")).unwrap_or("").trim_matches('"');
    if !version.contains(&format!("rustc {channel}.")) {
        return Err(Failure::new(
            format!("{} is running, not {channel}", version.trim()),
            format!("run `rustup toolchain install {channel}` and remove any RUSTUP_TOOLCHAIN override"),
        ));
    }
    Ok(version.trim().to_string())
}

fn wasm_target() -> Result<String> {
    let fix = "run `rustup target add wasm32-unknown-unknown` in the repository";
    let installed =
        util::output(Command::new("rustup").current_dir(util::root()).args(["target", "list", "--installed"]), fix)?;
    if installed.lines().any(|l| l.trim() == "wasm32-unknown-unknown") {
        Ok("installed".into())
    } else {
        Err(Failure::new("the wasm32-unknown-unknown target is missing", fix))
    }
}

fn clang() -> Result<String> {
    Ok(llvm::find()?.banner)
}

fn visual_studio() -> Result<String> {
    let fix = "install Visual Studio Build Tools with the \"Desktop development with C++\" workload";
    let program_files =
        std::env::var_os("ProgramFiles(x86)").map_or_else(|| PathBuf::from(r"C:\Program Files (x86)"), PathBuf::from);
    let vswhere = program_files.join("Microsoft Visual Studio/Installer/vswhere.exe");
    let found = util::output(
        Command::new(vswhere).args([
            "-latest",
            "-products",
            "*",
            "-requires",
            "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
            "-property",
            "installationVersion",
        ]),
        fix,
    )?;
    if found.trim().is_empty() {
        return Err(Failure::new("no C++ build tools were found", fix));
    }
    Ok(format!("version {}", found.trim()))
}

/// The newest Windows SDK that has both the DirectX 12 headers and the shader compiler.
fn windows_sdk() -> Result<String> {
    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10");
    let newest = std::fs::read_dir(kits.join("Include"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|v| kits.join("Include").join(v).join("um/d3d12.h").is_file())
        .filter(|v| kits.join("bin").join(v).join("x64/dxc.exe").is_file())
        .max_by_key(|v| v.split('.').filter_map(|n| n.parse::<u32>().ok()).collect::<Vec<_>>());
    newest.map(|v| format!("{v}, with dxc")).ok_or_else(|| {
        Failure::new(
            "no Windows SDK with DirectX 12 and the shader compiler was found",
            "add a Windows 11 SDK in the Visual Studio Installer",
        )
    })
}

/// Name and driver only. Whether a card has mesh shaders and ray tracing is asked of
/// DirectX itself by the graphics layer (milestone 5).
fn graphics() -> Result<String> {
    let cards = hardware::cards()?;
    if cards.is_empty() {
        return Err(Failure::new("Windows reports no graphics card", "install the card's driver"));
    }
    Ok(cards.iter().map(|c| format!("{} (driver {})", c.name, c.driver)).collect::<Vec<_>>().join(", "))
}

fn disk() -> Result<String> {
    let mut report = Vec::new();
    for path in [util::root(), util::cache_dir()?] {
        let free = hardware::free_gb(&path)?;
        if free < FREE_GB {
            return Err(Failure::new(
                format!("only {free} GB are free on the drive of {}", path.display()),
                format!("free at least {FREE_GB} GB, or move the cache with VALKYRIE_CACHE"),
            ));
        }
        report.push(format!("{free} GB free for {}", path.display()));
    }
    Ok(report.join("; "))
}

/// Not an error: `setup` creates it.
fn physx_build() -> Result<String> {
    let store = util::cache_dir()?.join("physx-lib");
    let built: Vec<&str> = physx::Variant::ALL
        .iter()
        .map(|v| v.name())
        .filter(|v| store.join(format!("latest-{v}.json")).is_file())
        .collect();
    Ok(if built.is_empty() { "not built yet; run `cargo xtask setup`".into() } else { built.join(" and ") })
}

type Check = (&'static str, fn() -> Result<String>);

pub fn doctor() -> Result {
    let checks: [Check; 8] = [
        ("Rust", rust),
        ("Wasm target", wasm_target),
        ("Clang", clang),
        ("C++ build tools", visual_studio),
        ("Windows SDK", windows_sdk),
        ("graphics", graphics),
        ("disk space", disk),
        ("PhysX", physx_build),
    ];
    let mut failed = 0;
    for (name, check) in checks {
        match check() {
            Ok(found) => println!("ok    {name}: {found}"),
            Err(failure) => {
                println!("FAIL  {name}: {failure}");
                failed += 1;
            }
        }
    }
    if failed == 0 {
        Ok(())
    } else {
        Err(Failure::new(format!("{failed} checks failed"), "follow the fix under each one"))
    }
}
