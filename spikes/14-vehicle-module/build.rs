//! Compiles the two thin C++ wrappers and links them to the PhysX and Jolt libraries that
//! spike 2 built. PHYS_LIBS is the folder holding physx_shim.lib and jolt_shim.lib.

fn main() {
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-env-changed=PHYS_LIBS");
    let hosted = std::env::var_os("CARGO_FEATURE_HOSTED").is_some();
    let physx = std::env::var("VALK_PHYSX").expect("set VALK_PHYSX (see build.sh)");

    let flags = |b: &mut cc::Build| {
        b.cpp(true).define("NDEBUG", None).warnings(false).opt_level(3);
        b.flag("/clang:-march=x86-64-v3").flag("/clang:-ffp-contract=off").flag("/EHsc");
    };
    let mut px = cc::Build::new();
    flags(&mut px);
    px.include(format!("{physx}/include")).flag("/std:c++17");
    px.define("PX_PHYSX_STATIC_LIB", None).define("DISABLE_CUDA_PHYSX", None);
    px.file("native/physx_world.cpp").compile("physx_world");
    if hosted {
        return; // the host links PhysX itself
    }
    let libs = std::env::var("PHYS_LIBS").expect("set PHYS_LIBS (see build.sh)");

    let mut jolt = cc::Build::new();
    flags(&mut jolt);
    jolt.include("../.tools/jolt").flag("/std:c++latest");
    for d in ["JPH_CROSS_PLATFORM_DETERMINISTIC", "JPH_USE_SSE4_1", "JPH_USE_SSE4_2", "JPH_USE_AVX", "JPH_USE_AVX2", "JPH_USE_F16C", "JPH_USE_LZCNT", "JPH_USE_TZCNT"] {
        jolt.define(d, None);
    }
    jolt.file("native/jolt_ref.cpp").compile("jolt_ref");

    println!("cargo:rustc-link-search=native={libs}");
    println!("cargo:rustc-link-lib=static=physx_shim");
    println!("cargo:rustc-link-lib=static=jolt_shim");
}
