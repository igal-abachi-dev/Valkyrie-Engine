//! Marks the build with a number made from the engine's sources. A journal is replayed only by
//! the engine that wrote it, and the crate version alone does not change with the code.

use std::path::{Path, PathBuf};

fn sources(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") {
            out.push(path);
        }
    }
}

fn main() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    // The lock file, the features and the compiler can change results as the sources can.
    let mut files =
        vec![crates.join("../Cargo.lock"), crates.join("../Cargo.toml"), crates.join("../rust-toolchain.toml")];
    for entry in std::fs::read_dir(&crates).into_iter().flatten().flatten() {
        let source = entry.path().join("src");
        println!("cargo:rerun-if-changed={}", source.display());
        sources(&source, &mut files);
        files.push(entry.path().join("Cargo.toml"));
    }
    for file in files.iter().filter(|f| f.extension().is_none_or(|x| x != "rs")) {
        println!("cargo:rerun-if-changed={}", file.display());
    }
    files.sort();
    // FNV-1a over names and text; line endings are left out, so that two checkouts agree.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |bytes: &[u8]| {
        for byte in bytes.iter().filter(|b| **b != b'\r') {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for file in files {
        add(file.strip_prefix(&crates).unwrap_or(&file).to_string_lossy().replace('\\', "/").as_bytes());
        add(&std::fs::read(&file).unwrap_or_default());
    }
    println!("cargo:rustc-env=VALKYRIE_BUILD={hash:016x}");
}
