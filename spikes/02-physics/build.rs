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

/// Every library source that the CPU engine needs, without the GPU and non-Windows parts.
fn physx(root: &Path) {
    let skip = ["gpu", "cuda", "unix", "linux", "mac", "android", "switch", "physxvehicle", "physxcharacterkinematic"];
    fn walk(dir: &Path, skip: &[&str], sources_out: &mut Vec<PathBuf>, includes: &mut Vec<PathBuf>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        entries.sort();
        let mut headers = false;
        for p in entries {
            let name = p.file_name().unwrap().to_string_lossy().to_lowercase();
            if p.is_dir() {
                if !skip.iter().any(|s| name == *s || ((*s == "gpu" || *s == "cuda") && name.contains(s))) {
                    walk(&p, skip, sources_out, includes);
                }
            } else if name.ends_with(".cpp") {
                sources_out.push(p);
            } else if name.ends_with(".h") {
                headers = true;
            }
        }
        // "include" and "src" are roots even when their headers sit one level down.
        let root = dir.file_name().is_some_and(|n| n == "include" || n == "src");
        if headers || root {
            includes.push(dir.to_path_buf());
        }
    }
    let (mut files, mut includes, mut unused) = (Vec::new(), Vec::new(), Vec::new());
    walk(&root.join("source"), &skip, &mut files, &mut includes);
    walk(&root.join("include"), &skip, &mut unused, &mut includes);
    let mut b = cc::Build::new();
    b.cpp(true).include(root.join("include")).includes(includes).include("native");
    flags(&mut b, true);
    // PhysX is C++17 code; newer standards reject some of it.
    b.flag(if b.get_compiler().is_like_msvc() { "/std:c++17" } else { "-std=c++17" });
    for d in ["PX_PHYSX_STATIC_LIB", "DISABLE_CUDA_PHYSX", "WIN32", "_CRT_SECURE_NO_WARNINGS"] {
        b.define(d, None);
    }
    b.define("PX_SUPPORT_GPU_PHYSX", "0").define("PX_SUPPORT_PVD", "0").define("PX_SUPPORT_OMNI_PVD", "0");
    b.files(files).file("native/physx_shim.cpp").compile("physx_shim");
}

fn main() {
    let tools = Path::new("../.tools");
    println!("cargo:rerun-if-changed=native");
    println!("cargo::rustc-check-cfg=cfg(physx)");
    println!("cargo:rerun-if-env-changed=VALK_PHYSX");

    // VALK_PHYSX=<PhysX checkout>/physx adds PhysX 5 (CPU only) as a fourth engine.
    if let Ok(root) = std::env::var("VALK_PHYSX") {
        physx(Path::new(&root));
        println!("cargo::rustc-cfg=physx");
    }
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
