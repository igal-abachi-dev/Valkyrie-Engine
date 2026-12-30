fn main() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../.tools/nvapi/amd64");
    println!("cargo:rustc-link-search=native={dir}");
    println!("cargo:rustc-link-lib=static=nvapi64");
    println!("cargo:rustc-link-lib=advapi32");
    println!("cargo:rustc-link-lib=user32");
}
