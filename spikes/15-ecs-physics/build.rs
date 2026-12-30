fn main() {
    println!("cargo:rerun-if-changed=native.cpp");
    let physx = std::env::var("VALK_PHYSX").expect("set VALK_PHYSX (see build.sh)");
    let libs = std::env::var("PHYS_LIBS").expect("set PHYS_LIBS (see build.sh)");
    let mut b = cc::Build::new();
    b.cpp(true).define("NDEBUG", None).warnings(false).opt_level(3);
    b.flag("/clang:-march=x86-64-v3").flag("/clang:-ffp-contract=off").flag("/EHsc").flag("/std:c++17");
    b.define("PX_PHYSX_STATIC_LIB", None).define("DISABLE_CUDA_PHYSX", None);
    b.include(format!("{physx}/include")).file("native.cpp").compile("ep");
    println!("cargo:rustc-link-search=native={libs}");
    println!("cargo:rustc-link-lib=static=physx_shim");
}
