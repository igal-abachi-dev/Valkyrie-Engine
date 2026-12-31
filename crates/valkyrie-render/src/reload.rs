//! Pipelines made from shader files, so that a changed file can be compiled again while the
//! program runs. Only what changed is rebuilt, and what fails to compile leaves the old one.

use std::path::PathBuf;
use valkyrie_core::{Error, Result};
use valkyrie_gpu::{Cull, Format, Gpu, MeshPipelineDesc, Pipeline, Profile, Shaders};

/// How to make a mesh shader pipeline from one file.
///
/// ```
/// use valkyrie_gpu::Format;
/// use valkyrie_render::MeshRecipe;
///
/// let recipe = MeshRecipe {
///     file: "city.hlsl",
///     mesh: "mesh",
///     pixel: Some("pixel"),
///     targets: vec![Format::Rg32Uint],
///     depth: Some(Format::Depth32),
///     ..MeshRecipe::default()
/// };
/// assert!(recipe.amplify.is_none());
/// ```
#[derive(Clone, Debug, Default)]
pub struct MeshRecipe {
    /// The shader file, within the set's folder.
    pub file: &'static str,
    /// The amplification shader's function, when there is one.
    pub amplify: Option<&'static str>,
    /// The mesh shader's function.
    pub mesh: &'static str,
    /// The pixel shader's function, when something is written but depth.
    pub pixel: Option<&'static str>,
    /// The formats drawn into.
    pub targets: Vec<Format>,
    /// The depth buffer's format.
    pub depth: Option<Format>,
    /// Which side of a triangle is left out.
    pub cull: Cull,
}

enum Recipe {
    Compute { file: &'static str, entry: &'static str },
    Mesh(MeshRecipe),
}

struct Entry {
    name: String,
    pipeline: Pipeline,
    recipe: Recipe,
    fingerprint: u64,
}

/// What a reload did.
///
/// ```no_run
/// # fn after(reloaded: valkyrie_render::Reloaded) {
/// for error in &reloaded.failed {
///     eprintln!("{error}");
/// }
/// println!("rebuilt {:?}", reloaded.rebuilt);
/// # }
/// ```
#[derive(Debug, Default)]
pub struct Reloaded {
    /// The pipelines that were replaced.
    pub rebuilt: Vec<String>,
    /// Those whose new source does not compile; they run as before.
    pub failed: Vec<Error>,
}

/// The pipelines of one shader folder.
///
/// ```no_run
/// use valkyrie_render::ShaderSet;
///
/// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// let mut set = ShaderSet::new("shaders")?;
/// let sky = set.compute(&mut gpu, "sky", "sky.hlsl", "main")?;
/// // After the file was edited:
/// assert!(set.reload(&mut gpu)?.failed.is_empty());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct ShaderSet {
    shaders: Shaders,
    entries: Vec<Entry>,
}

impl ShaderSet {
    /// An empty set for the shaders of `folder`.
    ///
    /// ```no_run
    /// let set = valkyrie_render::ShaderSet::new("shaders")?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn new(folder: impl Into<PathBuf>) -> Result<ShaderSet> {
        Ok(ShaderSet { shaders: Shaders::new(folder)?, entries: Vec::new() })
    }

    /// Makes a compute pipeline from `entry` of `file` and remembers how.
    ///
    /// ```no_run
    /// # fn add(set: &mut valkyrie_render::ShaderSet, gpu: &mut valkyrie_gpu::Gpu) -> valkyrie_core::Result<()> {
    /// let tone = set.compute(gpu, "tone", "tone.hlsl", "main")?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn compute(&mut self, gpu: &mut Gpu, name: &str, file: &'static str, entry: &'static str) -> Result<Pipeline> {
        self.add(gpu, name, Recipe::Compute { file, entry })
    }

    /// Makes a mesh shader pipeline and remembers how.
    ///
    /// ```no_run
    /// # fn add(set: &mut valkyrie_render::ShaderSet, gpu: &mut valkyrie_gpu::Gpu, recipe: valkyrie_render::MeshRecipe) -> valkyrie_core::Result<()> {
    /// let city = set.mesh(gpu, "city", recipe)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn mesh(&mut self, gpu: &mut Gpu, name: &str, recipe: MeshRecipe) -> Result<Pipeline> {
        self.add(gpu, name, Recipe::Mesh(recipe))
    }

    fn add(&mut self, gpu: &mut Gpu, name: &str, recipe: Recipe) -> Result<Pipeline> {
        let fingerprint = self.fingerprint(&recipe);
        let pipeline = self.build(gpu, name, &recipe)?;
        self.entries.push(Entry { name: name.into(), pipeline, recipe, fingerprint });
        Ok(pipeline)
    }

    fn fingerprint(&self, recipe: &Recipe) -> u64 {
        // One entry point stands for the file: what changes it changes the number.
        match recipe {
            Recipe::Compute { file, entry } => self.shaders.fingerprint(file, entry, Profile::Compute),
            Recipe::Mesh(mesh) => self.shaders.fingerprint(mesh.file, mesh.mesh, Profile::Mesh),
        }
    }

    fn build(&self, gpu: &mut Gpu, name: &str, recipe: &Recipe) -> Result<Pipeline> {
        match recipe {
            Recipe::Compute { file, entry } => {
                gpu.compute_pipeline(name, &self.shaders.compile(file, entry, Profile::Compute)?)
            }
            Recipe::Mesh(mesh) => {
                let part = |entry: Option<&str>, profile| {
                    entry.map(|e| self.shaders.compile(mesh.file, e, profile)).transpose()
                };
                gpu.mesh_pipeline(&MeshPipelineDesc {
                    name: name.into(),
                    amplify: part(mesh.amplify, Profile::Amplify)?,
                    mesh: self.shaders.compile(mesh.file, mesh.mesh, Profile::Mesh)?,
                    pixel: part(mesh.pixel, Profile::Pixel)?,
                    targets: mesh.targets.clone(),
                    depth: mesh.depth,
                    wireframe: false,
                    cull: mesh.cull,
                })
            }
        }
    }

    /// Rebuilds the pipelines whose file, or a file it includes, has changed. The pipelines
    /// keep their handles.
    ///
    /// ```no_run
    /// # fn frame(set: &mut valkyrie_render::ShaderSet, gpu: &mut valkyrie_gpu::Gpu) -> valkyrie_core::Result<()> {
    /// let reloaded = set.reload(gpu)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn reload(&mut self, gpu: &mut Gpu) -> Result<Reloaded> {
        let mut out = Reloaded::default();
        for at in 0..self.entries.len() {
            let now = self.fingerprint(&self.entries[at].recipe);
            if now == self.entries[at].fingerprint {
                continue;
            }
            // Remembered also on failure, so that a broken file is reported once.
            self.entries[at].fingerprint = now;
            let entry = &self.entries[at];
            match self.build(gpu, &entry.name, &entry.recipe) {
                Ok(new) => {
                    gpu.replace_pipeline(entry.pipeline, new)?;
                    out.rebuilt.push(entry.name.clone());
                }
                Err(error) => out.failed.push(error),
            }
        }
        Ok(out)
    }
}
