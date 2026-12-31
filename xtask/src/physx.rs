//! `cargo xtask setup`: fetch PhysX, build it once for the processor, and reuse it until a
//! setting changes. The build recipe comes from `spikes/02-physics/build.rs`, with the
//! character controller sources that it left out.

use crate::llvm::{self, Llvm};
use crate::util::{self, Failure, Result};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The release we measured in the spikes.
pub const TAG: &str = "110.3-omni-and-physx-5.9.1";
/// The commit behind `TAG`. A tag can move; a commit cannot.
pub const COMMIT: &str = "4f5f47733d72bc0966af6b1e469eb76acbae7d69";

/// The two libraries we build.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Variant {
    /// What games and benchmarks use.
    Release,
    /// Reports wrong use of the PhysX interface. For tests.
    Checked,
}

impl Variant {
    pub const ALL: [Variant; 2] = [Variant::Release, Variant::Checked];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Release => "release",
            Variant::Checked => "checked",
        }
    }
}

/// Compiler flags. Fused multiply-add stays off and fast-math is never used, so that two
/// builds give the same results. No GPU code, no debugger link.
pub fn flags(variant: Variant) -> Vec<&'static str> {
    let mut flags = vec![
        "/nologo",
        "/O2",
        "/MD",
        "/EHsc",
        "/std:c++17", // PhysX is C++17 code; newer standards reject some of it.
        "/clang:-march=x86-64-v3",
        "/clang:-ffp-contract=off",
        "-w",
        "/DNDEBUG",
        "/DWIN32",
        "/D_CRT_SECURE_NO_WARNINGS",
        "/DPX_PHYSX_STATIC_LIB",
        "/DDISABLE_CUDA_PHYSX",
        "/DPX_SUPPORT_GPU_PHYSX=0",
        "/DPX_SUPPORT_PVD=0",
        "/DPX_SUPPORT_OMNI_PVD=0",
    ];
    if variant == Variant::Checked {
        flags.push("/DPX_CHECKED=1");
    }
    flags
}

/// Folders of PhysX that we do not build: the GPU, other systems, and the vehicle library
/// (our own vehicle module replaces it).
fn skipped(folder: &str) -> bool {
    folder.contains("gpu")
        || folder.contains("cuda")
        || matches!(folder, "unix" | "linux" | "mac" | "android" | "switch" | "physxvehicle")
}

/// The source files and include folders of one PhysX checkout, in a fixed order.
pub struct Sources {
    pub files: Vec<PathBuf>,
    pub includes: Vec<PathBuf>,
}

pub fn sources(physx: &Path) -> Sources {
    let is = |ext: &'static str| move |p: &Path| p.extension().is_some_and(|e| e == ext);
    let files = util::files_below(&physx.join("source"), &skipped, &is("cpp"));
    let mut includes = vec![physx.join("include")];
    for top in ["source", "include"] {
        for header in util::files_below(&physx.join(top), &skipped, &is("h")) {
            includes.extend(header.parent().map(Path::to_path_buf));
        }
    }
    // "include" and "src" are roots even when their headers sit one level down.
    let mut folders = vec![physx.join("source")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if path.is_dir() && !skipped(&name) {
                if name == "include" || name == "src" {
                    includes.push(path.clone());
                }
                folders.push(path);
            }
        }
    }
    includes.sort();
    includes.dedup();
    Sources { files, includes }
}

/// The `physx` folder to build: `VALKYRIE_PHYSX_DIR`, or our own download in the cache.
/// Either way it must hold exactly `COMMIT`.
pub fn source_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("VALKYRIE_PHYSX_DIR") {
        let dir = PathBuf::from(dir);
        verify_checkout(&dir)?;
        return Ok(dir);
    }
    let checkout = util::cache_dir()?.join(format!("physx-{}", &COMMIT[..7]));
    let dir = checkout.join("physx");
    if std::fs::read_to_string(dir.join(".valkyrie-commit")).is_ok_and(|c| c.trim() == COMMIT) {
        return Ok(dir);
    }
    download(&checkout)?;
    util::write(&dir.join(".valkyrie-commit"), COMMIT)?;
    Ok(dir)
}

/// A folder given by hand: a git checkout at `COMMIT` without local changes. Only reads.
fn verify_checkout(dir: &Path) -> Result {
    let fix = format!("point VALKYRIE_PHYSX_DIR at the `physx` folder of tag {TAG}, or unset it to download one");
    if !dir.join("include").join("PxPhysicsAPI.h").is_file() {
        return Err(Failure::new(format!("{} has no include/PxPhysicsAPI.h", dir.display()), fix));
    }
    if std::fs::read_to_string(dir.join(".valkyrie-commit")).is_ok_and(|c| c.trim() == COMMIT) {
        return Ok(());
    }
    let git = |args: &[&str]| util::output(Command::new("git").arg("-C").arg(dir).args(args), &fix);
    let head = git(&["rev-parse", "HEAD"])?;
    if head.trim() != COMMIT {
        return Err(Failure::new(format!("{} is at commit {}, not {COMMIT}", dir.display(), head.trim()), fix));
    }
    let changed = git(&["--no-optional-locks", "status", "--porcelain", "--untracked-files=no", "--", "."])?;
    if !changed.trim().is_empty() {
        return Err(Failure::new(format!("{} has local changes:\n{changed}", dir.display()), fix));
    }
    Ok(())
}

/// Downloads the archive of `COMMIT` over HTTPS and unpacks its `physx` folder.
fn download(checkout: &Path) -> Result {
    let fix = "check the network connection and free disk space, then run `cargo xtask setup` again";
    let fail = |e: std::io::Error| Failure::new(format!("{}: {e}", checkout.display()), fix);
    std::fs::create_dir_all(checkout).map_err(fail)?;
    let archive = checkout.join("physx.tar.gz");
    let url = format!("https://github.com/NVIDIA-Omniverse/PhysX/archive/{COMMIT}.tar.gz");
    println!("downloading {url}");
    util::run(
        Command::new(util::system32("curl.exe")).args(["-L", "--fail", "--retry", "3", "-o"]).arg(&archive).arg(&url),
        fix,
    )?;
    println!("unpacking");
    // A half-unpacked folder from an earlier attempt must not be built.
    let unpacked = checkout.join("physx");
    if unpacked.exists() {
        std::fs::remove_dir_all(&unpacked).map_err(fail)?;
    }
    util::run(
        Command::new(util::system32("tar.exe"))
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(checkout)
            .arg("--strip-components=1")
            .arg(format!("PhysX-{COMMIT}/physx/*")),
        fix,
    )?;
    std::fs::remove_file(&archive).map_err(fail)
}

/// A built library and what it was built from.
pub struct Library {
    pub lib: PathBuf,
    pub includes: Vec<PathBuf>,
}

/// What decides whether a library can be reused. Stored beside it as JSON.
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
pub struct Manifest {
    pub commit: String,
    pub compiler: String,
    pub flags: Vec<String>,
    pub files: Vec<String>,
}

impl Manifest {
    pub fn key(&self) -> String {
        let parts = [self.commit.as_str(), self.compiler.as_str()];
        let lists = self.flags.iter().chain(&self.files).map(String::as_str);
        util::digest(parts.into_iter().chain(lists))[..16].to_string()
    }

    /// Why a library built from `old` cannot be used for `self`, in words.
    pub fn changes_since(&self, old: &Manifest) -> Vec<String> {
        let mut why = Vec::new();
        if self.commit != old.commit {
            why.push(format!("PhysX commit changed from {} to {}", old.commit, self.commit));
        }
        if self.compiler != old.compiler {
            why.push(format!("compiler changed from {:?} to {:?}", old.compiler, self.compiler));
        }
        let differ = |a: &[String], b: &[String]| -> Vec<String> {
            let gone = a.iter().filter(|x| !b.contains(x)).map(|x| format!("-{x}"));
            gone.chain(b.iter().filter(|x| !a.contains(x)).map(|x| format!("+{x}"))).collect()
        };
        let flags = differ(&old.flags, &self.flags);
        if !flags.is_empty() {
            why.push(format!("flags changed: {}", flags.join(" ")));
        }
        let files = differ(&old.files, &self.files);
        if !files.is_empty() {
            why.push(format!("file list changed: {} files, such as {}", files.len(), files[0]));
        }
        why
    }
}

/// Tells `valkyrie-physics`'s build script where the library is and how it was compiled, so
/// that the code around PhysX is built the same way.
fn record(llvm: &Llvm, store: &Path, variant: Variant, folder: &Path) -> Result {
    let mut lines = format!(
        "folder={}\nclang_cl={}\nllvm_lib={}\n",
        folder.display(),
        llvm.clang_cl.display(),
        llvm.llvm_lib.display()
    );
    for flag in flags(variant) {
        lines.push_str(&format!("flag={flag}\n"));
    }
    util::write(&store.join(format!("build-{}.txt", variant.name())), &lines)
}

/// The library for one variant, compiled only if no cached one matches.
pub fn library(llvm: &Llvm, physx: &Path, variant: Variant) -> Result<Library> {
    let found = sources(physx);
    let manifest = Manifest {
        commit: COMMIT.to_string(),
        compiler: llvm.banner.clone(),
        flags: flags(variant).iter().map(|f| f.to_string()).collect(),
        files: found.files.iter().map(|f| util::relative(f, physx)).collect(),
    };
    let store = util::cache_dir()?.join("physx-lib");
    let folder = store.join(format!("{}-{}", variant.name(), manifest.key()));
    let lib = folder.join("physx.lib");
    let done = folder.join("manifest.json");
    let latest = store.join(format!("latest-{}.json", variant.name()));
    let library = || Library { lib: lib.clone(), includes: found.includes.clone() };
    let json = serde_json::to_string_pretty(&manifest).expect("strings only");

    // The manifest is written last, so its presence means the library is complete.
    if done.is_file() && lib.is_file() {
        println!("physx {}: up to date ({})", variant.name(), folder.display());
        util::write(&latest, &json)?;
        record(llvm, &store, variant, &folder)?;
        return Ok(library());
    }
    let previous = std::fs::read_to_string(&latest).ok().and_then(|t| serde_json::from_str::<Manifest>(&t).ok());
    let why = match previous {
        None => vec!["no earlier build".to_string()],
        Some(old) => {
            let mut why = manifest.changes_since(&old);
            if why.is_empty() {
                why.push("the cached library is missing".to_string());
            }
            why
        }
    };
    println!("physx {}: building, because {}", variant.name(), why.join("; "));
    compile(llvm, physx, &found, variant, &folder, &lib)?;
    util::write(&done, &json)?;
    util::write(&latest, &json)?;
    record(llvm, &store, variant, &folder)?;
    Ok(library())
}

fn compile(llvm: &Llvm, physx: &Path, found: &Sources, variant: Variant, folder: &Path, lib: &Path) -> Result {
    let objects = folder.join("obj");
    let _ = std::fs::remove_dir_all(&objects);
    let fail = |e: std::io::Error| Failure::new(format!("{}: {e}", folder.display()), "check the cache folder");
    std::fs::create_dir_all(&objects).map_err(fail)?;

    let include_file = folder.join("includes.rsp");
    let mut arguments = String::new();
    for include in &found.includes {
        arguments.push_str(&format!("\"/I{}\"\n", include.display()).replace('\\', "/"));
    }
    util::write(&include_file, &arguments)?;

    let next = AtomicUsize::new(0);
    let failed: Mutex<Option<Failure>> = Mutex::new(None);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    let object = |index: usize| {
        let name = found.files[index].file_stem().unwrap_or_default().to_string_lossy();
        objects.join(format!("{index:04}-{name}.obj"))
    };
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while failed.lock().expect("no worker panics").is_none() {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(file) = found.files.get(index) else { break };
                    let mut command = Command::new(&llvm.clang_cl);
                    command.args(flags(variant)).arg(format!("@{}", include_file.display())).arg("/c").arg(file);
                    command.arg(format!("/Fo{}", object(index).display()));
                    if let Err(e) = util::output(&mut command, "see the compiler message above") {
                        failed.lock().expect("no worker panics").get_or_insert(e);
                    }
                }
            });
        }
    });
    if let Some(error) = failed.into_inner().expect("no worker panics") {
        return Err(error);
    }

    let list = folder.join("objects.rsp");
    let names: String =
        (0..found.files.len()).map(|i| format!("\"{}\"\n", object(i).display()).replace('\\', "/")).collect();
    util::write(&list, &names)?;
    println!("physx {}: compiled {} files from {}", variant.name(), found.files.len(), physx.display());
    util::output(
        Command::new(&llvm.llvm_lib)
            .arg("/nologo")
            .arg(format!("/out:{}", lib.display()))
            .arg(format!("@{}", list.display())),
        "check free disk space",
    )?;
    std::fs::remove_dir_all(&objects).map_err(fail)
}

/// Builds `native/physx/smoke.cpp` against the library and runs it: the same pile of boxes
/// twice, on 1 and on 8 threads, compared bit for bit after every step.
pub fn smoke(llvm: &Llvm, library: &Library, variant: Variant) -> Result {
    let source = util::root().join("native").join("physx").join("smoke.cpp");
    let folder = library.lib.parent().expect("the library is in a folder");
    // Named after its source, so an unchanged test is run again without being compiled again.
    let key = util::digest([util::read(&source)?.as_str()]);
    let program = folder.join(format!("smoke-{}.exe", &key[..8]));
    let object = folder.join("smoke.obj");
    let run = || -> Result {
        print!("physx {}: ", variant.name());
        let out = util::output(&mut Command::new(&program), "the PhysX build does not repeat its own results")?;
        print!("{out}");
        Ok(())
    };
    if program.is_file() {
        return run();
    }
    let fix = "see the compiler message above; `cargo xtask doctor` checks the Windows SDK";
    let mut compile = Command::new(&llvm.clang_cl);
    compile.args(flags(variant));
    for include in &library.includes {
        compile.arg(format!("/I{}", include.display()));
    }
    compile.arg("/c").arg(format!("/Fo{}", object.display())).arg("--").arg(&source);
    util::output(&mut compile, fix)?;
    let mut link = Command::new(&llvm.clang_cl);
    link.args(["/nologo", "/MD", "-fuse-ld=lld"]).arg(format!("/Fe{}", program.display()));
    util::output(link.arg(&object).arg(&library.lib), fix)?;
    run()
}

/// Fetches, builds and smoke-tests both variants.
pub fn setup() -> Result {
    let llvm = llvm::find()?;
    let physx = source_dir()?;
    for variant in Variant::ALL {
        let built = library(&llvm, &physx, variant)?;
        smoke(&llvm, &built, variant)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        Manifest {
            commit: COMMIT.into(),
            compiler: "clang version 23.1.7".into(),
            flags: vec!["/O2".into()],
            files: vec!["source/a.cpp".into()],
        }
    }

    #[test]
    fn every_setting_changes_the_cache_key_and_is_named() {
        let old = manifest();
        let changed = [
            Manifest { commit: "other".into(), ..manifest() },
            Manifest { compiler: "clang version 24".into(), ..manifest() },
            Manifest { flags: vec!["/O1".into()], ..manifest() },
            Manifest { files: vec!["source/b.cpp".into()], ..manifest() },
        ];
        for new in changed {
            assert_ne!(new.key(), old.key());
            assert_eq!(new.changes_since(&old).len(), 1, "{new:?}");
        }
        assert_eq!(manifest().key(), old.key());
        assert!(manifest().changes_since(&old).is_empty());
    }

    #[test]
    fn flags_keep_results_repeatable() {
        for variant in Variant::ALL {
            let flags = flags(variant);
            assert!(flags.contains(&"/clang:-ffp-contract=off"));
            assert!(!flags.iter().any(|f| f.contains("fast")), "{flags:?}");
        }
    }

    #[test]
    fn gpu_and_other_platforms_are_left_out_but_the_character_controller_is_not() {
        let dir = util::tests::folder("sources");
        for file in [
            "source/physx/src/NpScene.cpp",
            "source/physxcharacterkinematic/src/CctController.cpp",
            "source/physxgpu/src/a.cpp",
            "source/gpunarrowphase/src/b.cpp",
            "source/foundation/linux/c.cpp",
            "source/physxvehicle/src/d.cpp",
        ] {
            util::write(&dir.join(file), "").unwrap();
        }
        let files: Vec<String> = sources(&dir).files.iter().map(|f| util::relative(f, &dir)).collect();
        assert_eq!(files, ["source/physx/src/NpScene.cpp", "source/physxcharacterkinematic/src/CctController.cpp"]);
    }
}
