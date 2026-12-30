//! The vehicle module's build script asks for these libraries; a dependent must pass them on.
fn main() {
    println!("cargo:rerun-if-env-changed=PHYS_LIBS");
    if let Ok(libs) = std::env::var("PHYS_LIBS") {
        println!("cargo:rustc-link-search=native={libs}");
    }
}
