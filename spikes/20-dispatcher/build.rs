//! Compiles shim.cpp and links the PhysX library `cargo xtask setup` built.
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    let local = PathBuf::from(env::var_os("LOCALAPPDATA").expect("Windows"));
    let cache = env::var_os("VALKYRIE_CACHE").map_or_else(|| local.join("valkyrie"), PathBuf::from);
    let physx = fs::read_dir(cache.join("physx-lib"))
        .expect("run `cargo xtask setup` first")
        .flatten()
        .map(|e| e.path())
        .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("release-")) && p.join("physx.lib").is_file())
        .expect("run `cargo xtask setup` first");
    let llvm = env::var_os("LLVM_BIN").map_or_else(|| local.join("valkyrie-spikes/llvm-23.1.7/bin"), PathBuf::from);
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets it"));
    let run = |command: &mut Command| assert!(command.status().expect("starts").success(), "{command:?} failed");
    let object = out.join("shim.obj");
    run(Command::new(llvm.join("clang-cl.exe"))
        .args(["/nologo", "/O2", "/MD", "/EHsc", "/std:c++17", "/clang:-march=x86-64-v3", "/clang:-ffp-contract=off", "-w"])
        .args(["/DNDEBUG", "/DPX_PHYSX_STATIC_LIB", "/DDISABLE_CUDA_PHYSX", "/DPX_SUPPORT_GPU_PHYSX=0"])
        .args(["/DPX_SUPPORT_PVD=0", "/DPX_SUPPORT_OMNI_PVD=0"])
        .arg(format!("@{}", physx.join("includes.rsp").display()))
        .args(["/c", "shim.cpp"])
        .arg(format!("/Fo{}", object.display())));
    run(Command::new(llvm.join("llvm-lib.exe"))
        .arg("/nologo")
        .arg(format!("/out:{}", out.join("shim.lib").display()))
        .arg(&object));
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=native={}", physx.display());
    println!("cargo:rustc-link-lib=static=shim");
    println!("cargo:rustc-link-lib=static=physx");
    println!("cargo:rerun-if-changed=shim.cpp");
}
