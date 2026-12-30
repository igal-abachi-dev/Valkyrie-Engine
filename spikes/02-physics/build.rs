use std::path::{Path, PathBuf};

fn sources(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            sources(&p, ext, out);
        } else if p.extension().is_some_and(|e| e == ext) {
            out.push(p);
        }
    }
}

fn flags(b: &mut cc::Build, cpp: bool) {
    b.define("NDEBUG", None).warnings(false).opt_level(3);
    if b.get_compiler().is_like_msvc() {
        // clang-cl
        // VALK_AVX2=1: build for AVX2. Fused multiply-add stays off, for determinism.
        let arch = if std::env::var_os("VALK_AVX2").is_some() { "/clang:-march=x86-64-v3" } else { "/clang:-march=x86-64-v2" };
        b.flag(arch).flag("/clang:-ffp-contract=off");
        b.flag(if cpp { "/std:c++latest" } else { "/std:c17" });
        if cpp {
            b.flag("/EHsc");
        }
    } else {
        b.flag("-ffp-contract=off").flag(if cpp { "-std=c++23" } else { "-std=gnu17" });
        b.flag_if_supported("-msse4.2").flag_if_supported("-mpopcnt");
    }
}

fn main() {
    let tools = Path::new("../.tools");
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-env-changed=VALK_AVX2");

    let mut jolt = cc::Build::new();
    jolt.cpp(true).include(tools.join("jolt")).include("native");
    flags(&mut jolt, true);
    for d in ["JPH_CROSS_PLATFORM_DETERMINISTIC", "JPH_USE_SSE4_1", "JPH_USE_SSE4_2"] {
        jolt.define(d, None);
    }
    let mut files = Vec::new();
    sources(&tools.join("jolt/Jolt"), "cpp", &mut files);
    if std::env::var_os("VALK_AVX2").is_some() {
        for d in ["JPH_USE_AVX", "JPH_USE_AVX2", "JPH_USE_F16C", "JPH_USE_LZCNT", "JPH_USE_TZCNT"] {
            jolt.define(d, None);
        }
    }
    jolt.files(files).file("native/jolt_shim.cpp").compile("jolt_shim");

    let mut box3d = cc::Build::new();
    box3d.include(tools.join("box3d/include")).include(tools.join("box3d/src")).include("native");
    flags(&mut box3d, false);
    let mut files = Vec::new();
    sources(&tools.join("box3d/src"), "c", &mut files);
    box3d.files(files).file("native/box3d_shim.c").compile("box3d_shim");
}
