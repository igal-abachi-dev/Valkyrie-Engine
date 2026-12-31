//! Compiles `native/physics/shim.cpp` and links the PhysX library `cargo xtask setup` built,
//! with the compiler and the flags it recorded.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn main() {
    let cache = env::var_os("VALKYRIE_CACHE").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env::var_os("LOCALAPPDATA").expect("Windows sets LOCALAPPDATA")).join("valkyrie")
    });
    let record = cache.join("physx-lib").join("build-release.txt");
    println!("cargo:rerun-if-changed={}", record.display());
    println!("cargo:rerun-if-env-changed=VALKYRIE_CACHE");
    let text = fs::read_to_string(&record)
        .unwrap_or_else(|e| panic!("PhysX is not built ({}: {e}): run `cargo xtask setup`", record.display()));
    let one = |key: &str| {
        let found = text.lines().find_map(|l| l.strip_prefix(key).and_then(|l| l.strip_prefix('=')));
        PathBuf::from(found.unwrap_or_else(|| panic!("{}: no `{key}`; run `cargo xtask setup`", record.display())))
    };
    let flags = text.lines().filter_map(|l| l.strip_prefix("flag="));
    let (folder, clang, librarian) = (one("folder"), one("clang_cl"), one("llvm_lib"));

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../native/physics");
    for file in ["shim.cpp", "shim.h"] {
        println!("cargo:rerun-if-changed={}", root.join(file).display());
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let object = out.join("shim.obj");
    let run = |command: &mut Command| {
        let status = command.status().unwrap_or_else(|e| panic!("{command:?}: {e}; run `cargo xtask doctor`"));
        assert!(status.success(), "{command:?} failed");
    };
    run(Command::new(clang)
        .args(flags)
        .arg(format!("@{}", folder.join("includes.rsp").display()))
        .arg("/c")
        .arg(format!("/Fo{}", object.display()))
        .arg("--")
        .arg(root.join("shim.cpp")));
    run(Command::new(librarian)
        .arg("/nologo")
        .arg(format!("/out:{}", out.join("valkyrie_shim.lib").display()))
        .arg(&object));
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=native={}", folder.display());
    println!("cargo:rustc-link-lib=static=valkyrie_shim");
    println!("cargo:rustc-link-lib=static=physx");
}
