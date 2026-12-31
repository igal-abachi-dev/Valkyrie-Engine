//! HLSL to the byte code the card takes, with the compiler of the Windows SDK. What was compiled
//! before is kept, under a number made from the source, everything it includes and how it was
//! compiled.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use valkyrie_core::{Error, Hasher64, Result};

/// Tells apart the files that one program is writing at the same time.
static WRITING: AtomicU32 = AtomicU32::new(0);

/// Which kind of shader an entry point is. All are Shader Model 6.6.
///
/// ```
/// assert_eq!(valkyrie_gpu::Profile::Mesh.name(), "ms_6_6");
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Profile {
    /// `[numthreads]`, run by a dispatch.
    Compute,
    /// Decides what a mesh shader is to draw.
    Amplify,
    /// Makes vertices and triangles.
    Mesh,
    /// Writes what one pixel shows.
    Pixel,
}

impl Profile {
    /// The name the compiler knows it by.
    ///
    /// ```
    /// assert_eq!(valkyrie_gpu::Profile::Pixel.name(), "ps_6_6");
    /// ```
    pub fn name(self) -> &'static str {
        match self {
            Profile::Compute => "cs_6_6",
            Profile::Amplify => "as_6_6",
            Profile::Mesh => "ms_6_6",
            Profile::Pixel => "ps_6_6",
        }
    }
}

/// One thing the shader compiler said was wrong.
///
/// ```
/// use valkyrie_gpu::ShaderError;
///
/// let error = ShaderError { file: "sky.hlsl".into(), line: 4, column: 9, message: "what".into() };
/// assert_eq!(error.to_string(), "sky.hlsl:4:9: what");
/// ```
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ShaderError {
    /// The file, as the compiler names it.
    pub file: String,
    /// From 1; 0 when the compiler gave none.
    pub line: u32,
    /// From 1; 0 when the compiler gave none.
    pub column: u32,
    /// What is wrong.
    pub message: String,
}

impl std::fmt::Display for ShaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}:{}: {}", self.file, self.line, self.column, self.message)
    }
}

/// Compiles the shaders of one folder.
///
/// ```no_run
/// use valkyrie_gpu::{Profile, Shaders};
///
/// let shaders = Shaders::new("shaders")?;
/// let code = shaders.compile("visibility.hlsl", "mesh", Profile::Mesh)?;
/// assert!(!code.is_empty());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Debug)]
pub struct Shaders {
    folder: PathBuf,
    compiler: PathBuf,
    kept: PathBuf,
}

/// Everything that is the same for every compile. Changing it changes every hash.
const FLAGS: [&str; 6] = ["-nologo", "-O3", "-HV", "2021", "-enable-16bit-types", "-WX"];

impl Shaders {
    /// The shaders of `folder`. Fails when the folder or the compiler is not there.
    ///
    /// ```no_run
    /// let shaders = valkyrie_gpu::Shaders::new("shaders")?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn new(folder: impl Into<PathBuf>) -> Result<Shaders> {
        let folder = folder.into();
        if !folder.is_dir() {
            let message = format!("there is no shader folder {}", folder.display());
            return Err(Error::new("gpu.no_shaders", message, "run from a full copy of the engine"));
        }
        Ok(Shaders { folder, compiler: find_compiler()?, kept: cache_folder() })
    }

    /// The folder.
    ///
    /// ```no_run
    /// let shaders = valkyrie_gpu::Shaders::new("shaders")?;
    /// assert!(shaders.folder().ends_with("shaders"));
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The byte code of `entry` in `file`, compiled now or kept from before. The error has
    /// code `gpu.shader` and names the file and line of the first mistake; [`Shaders::check`]
    /// gives them all.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Profile, Shaders};
    ///
    /// let code = Shaders::new("shaders")?.compile("clear.hlsl", "main", Profile::Compute)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn compile(&self, file: &str, entry: &str, profile: Profile) -> Result<Vec<u8>> {
        self.build(file, entry, profile).map_err(|errors| {
            let more = if errors.len() > 1 { format!(" (and {} more)", errors.len() - 1) } else { String::new() };
            let message = format!("{}{more}", errors[0]);
            Error::new("gpu.shader", message, "correct the shader; the one that runs is kept until it compiles")
        })
    }

    /// What is wrong with `entry` in `file`: nothing when it compiles.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Profile, Shaders};
    ///
    /// assert!(Shaders::new("shaders")?.check("clear.hlsl", "main", Profile::Compute).is_empty());
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn check(&self, file: &str, entry: &str, profile: Profile) -> Vec<ShaderError> {
        self.build(file, entry, profile).err().unwrap_or_default()
    }

    /// The number that names what `file` would compile to now: it changes when the file or
    /// anything it includes does.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Profile, Shaders};
    ///
    /// let shaders = Shaders::new("shaders")?;
    /// let now = shaders.fingerprint("clear.hlsl", "main", Profile::Compute);
    /// assert_eq!(now, shaders.fingerprint("clear.hlsl", "main", Profile::Compute));
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn fingerprint(&self, file: &str, entry: &str, profile: Profile) -> u64 {
        let mut hasher = Hasher64::new();
        for part in FLAGS.iter().copied().chain([entry, profile.name()]) {
            hasher.write_bytes(part.as_bytes());
        }
        hasher.write_bytes(self.compiler.to_string_lossy().as_bytes());
        let mut seen = Vec::new();
        add_source(&self.folder.join(file), &mut seen, &mut hasher);
        hasher.finish()
    }

    fn build(&self, file: &str, entry: &str, profile: Profile) -> std::result::Result<Vec<u8>, Vec<ShaderError>> {
        let plain = |message: String| vec![ShaderError { file: file.into(), line: 0, column: 0, message }];
        let read = self.fingerprint(file, entry, profile);
        let name = format!("{read:016x}.dxil");
        let kept = self.kept.join(&name);
        if let Ok(code) = std::fs::read(&kept) {
            return Ok(code);
        }
        std::fs::create_dir_all(&self.kept).map_err(|e| plain(format!("{}: {e}", self.kept.display())))?;
        // Written aside and renamed, so that another program never reads half a file.
        let number = WRITING.fetch_add(1, Ordering::Relaxed);
        let fresh = self.kept.join(format!("{name}.{}.{number}", std::process::id()));
        let output = Command::new(&self.compiler)
            .args(FLAGS)
            .args(["-T", profile.name(), "-E", entry, "-Fo"])
            .arg(&fresh)
            .arg(file)
            .current_dir(&self.folder)
            .output()
            .map_err(|e| plain(format!("{}: {e}", self.compiler.display())))?;
        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            let mut errors: Vec<ShaderError> = said.lines().filter_map(read_error).collect();
            if errors.is_empty() {
                errors = plain(said.trim().to_string());
            }
            return Err(errors);
        }
        let code = std::fs::read(&fresh).map_err(|e| plain(format!("{}: {e}", fresh.display())))?;
        // A file saved while it was being compiled: the code is not that of what was hashed.
        if self.fingerprint(file, entry, profile) != read || std::fs::rename(&fresh, &kept).is_err() {
            let _ = std::fs::remove_file(&fresh);
        }
        Ok(code)
    }
}

/// A file and, in the order named, every file it includes, each once.
fn add_source(path: &Path, seen: &mut Vec<PathBuf>, hasher: &mut Hasher64) {
    if seen.iter().any(|p| p == path) {
        return;
    }
    seen.push(path.to_path_buf());
    let Ok(text) = std::fs::read_to_string(path) else {
        hasher.write_bytes(b"missing");
        return;
    };
    hasher.write_bytes(text.as_bytes());
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix("#include") else { continue };
        let Some(name) = rest.trim().strip_prefix('"').and_then(|r| r.split('"').next()) else { continue };
        add_source(&path.with_file_name(name), seen, hasher);
    }
}

/// `file.hlsl:12:5: error: what is wrong`.
fn read_error(line: &str) -> Option<ShaderError> {
    let (at, message) = line.split_once(": error: ")?;
    let mut parts = at.rsplitn(3, ':');
    let column = parts.next()?.parse().ok()?;
    let line = parts.next()?.parse().ok()?;
    let file = parts.next()?.to_string();
    Some(ShaderError { file, line, column, message: message.to_string() })
}

fn cache_folder() -> PathBuf {
    let base = std::env::var_os("VALKYRIE_CACHE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("valkyrie")));
    base.unwrap_or_else(std::env::temp_dir).join("shaders")
}

/// The newest `dxc.exe` of the installed Windows SDK, or the one `VALKYRIE_DXC` names.
fn find_compiler() -> Result<PathBuf> {
    if let Some(named) = std::env::var_os("VALKYRIE_DXC") {
        return Ok(PathBuf::from(named));
    }
    let programs = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from).unwrap_or_default();
    let versions = std::fs::read_dir(programs.join("Windows Kits/10/bin")).into_iter().flatten().flatten();
    let mut found: Vec<(Vec<u32>, PathBuf)> = versions
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let version = name.split('.').map(str::parse).collect::<std::result::Result<Vec<u32>, _>>().ok()?;
            let compiler = entry.path().join("x64/dxc.exe");
            compiler.is_file().then_some((version, compiler))
        })
        .collect();
    found.sort();
    found.pop().map(|(_, path)| path).ok_or_else(|| {
        let message = "the shader compiler dxc.exe was not found";
        Error::new("gpu.no_compiler", message, "install the Windows 11 SDK, or set VALKYRIE_DXC")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_read_with_their_place() {
        let line = "city.hlsl:12:5: error: use of undeclared identifier 'x'";
        let error = read_error(line).expect("an error");
        assert_eq!((error.file.as_str(), error.line, error.column), ("city.hlsl", 12, 5));
        assert!(read_error("  double4 x = 1;").is_none());
        // A full path has a colon of its own.
        let full = read_error(r"D:\a\city.hlsl:3:1: error: bad").expect("an error");
        assert_eq!((full.file.as_str(), full.line), (r"D:\a\city.hlsl", 3));
    }
}
