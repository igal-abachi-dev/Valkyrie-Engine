//! The frame as passes that declare what they read and write. The order is that in which they
//! are declared; the graph refuses one that reads what no earlier pass wrote. From the
//! declarations follow the barriers and the lifetimes, and so which textures may share memory.

use crate::plan::{Want, place};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use valkyrie_core::{Error, Result};
use valkyrie_gpu::{Accel, Buffer, BufferDesc, Commands, Gpu, Heap, Res, State, Texture, TextureDesc};

/// A resource as one graph knows it.
///
/// ```
/// let mut graph = valkyrie_render::Graph::new();
/// let desc = valkyrie_gpu::TextureDesc::new("depth", 8, 8, valkyrie_gpu::Format::Depth32);
/// let depth: valkyrie_render::ResourceId = graph.texture(desc.target());
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct ResourceId(usize);

enum Kind {
    /// Lives within the frame.
    Texture(TextureDesc),
    Buffer(BufferDesc),
    /// Belongs to the caller.
    Imported(Res),
    /// Last frame's and this frame's copy of a texture that lasts.
    Previous(TextureDesc),
    Current(TextureDesc),
}

struct Resource {
    name: String,
    kind: Kind,
}

type Record<'a> = Box<dyn FnOnce(&mut PassContext<'_, '_>) -> Result<()> + 'a>;

struct Pass<'a> {
    name: String,
    reads: Vec<(ResourceId, State)>,
    writes: Vec<(ResourceId, State)>,
    record: Record<'a>,
}

/// The passes of one frame.
///
/// ```no_run
/// use valkyrie_gpu::{BufferDesc, State};
/// use valkyrie_render::Graph;
///
/// let mut graph = Graph::new();
/// let list = graph.buffer(BufferDesc::new("list", 1024, 4));
/// graph.pass("cull").writes(list, State::Storage).run(move |pass| {
///     let index = pass.storage_index(list)?;
///     Ok(())
/// });
/// ```
#[derive(Default)]
pub struct Graph<'a> {
    resources: Vec<Resource>,
    passes: Vec<Pass<'a>>,
    leave: Vec<(ResourceId, State)>,
}

impl<'a> Graph<'a> {
    /// A graph with nothing in it.
    ///
    /// ```
    /// let graph = valkyrie_render::Graph::new();
    /// ```
    pub fn new() -> Graph<'a> {
        Graph::default()
    }

    fn add(&mut self, name: String, kind: Kind) -> ResourceId {
        self.resources.push(Resource { name, kind });
        ResourceId(self.resources.len() - 1)
    }

    /// A texture that lives only within this frame. Its memory may hold other textures before
    /// and after its life, so the first pass that writes it must write all it later reads.
    ///
    /// ```
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// let mut graph = valkyrie_render::Graph::new();
    /// let light = graph.texture(TextureDesc::new("light", 64, 64, Format::Rgba16Float).storage());
    /// ```
    pub fn texture(&mut self, desc: TextureDesc) -> ResourceId {
        self.add(desc.name.clone(), Kind::Texture(desc))
    }

    /// A buffer written and read within this frame.
    ///
    /// ```
    /// let mut graph = valkyrie_render::Graph::new();
    /// let list = graph.buffer(valkyrie_gpu::BufferDesc::new("list", 64, 4));
    /// ```
    pub fn buffer(&mut self, desc: BufferDesc) -> ResourceId {
        self.add(desc.name.clone(), Kind::Buffer(desc))
    }

    /// Something the caller owns and keeps: geometry, a scene to trace, the picture's target.
    ///
    /// ```no_run
    /// # fn frame(graph: &mut valkyrie_render::Graph, texture: valkyrie_gpu::Texture) {
    /// let output = graph.import("output", texture);
    /// # }
    /// ```
    pub fn import(&mut self, name: &str, resource: impl Into<Res>) -> ResourceId {
        self.add(name.into(), Kind::Imported(resource.into()))
    }

    /// A texture that lasts from frame to frame, as two: what the last frame wrote and what
    /// this one writes. See [`PassContext::history_valid`] for when the first holds nothing.
    ///
    /// ```
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// let mut graph = valkyrie_render::Graph::new();
    /// let (before, now) = graph.history(TextureDesc::new("smoothed", 8, 8, Format::Rgba16Float).storage());
    /// assert_ne!(before, now);
    /// ```
    pub fn history(&mut self, desc: TextureDesc) -> (ResourceId, ResourceId) {
        let before = self.add(format!("{} before", desc.name), Kind::Previous(desc.clone()));
        let now = self.add(desc.name.clone(), Kind::Current(desc));
        (before, now)
    }

    /// Adds a pass after those added so far.
    ///
    /// ```
    /// let mut graph = valkyrie_render::Graph::new();
    /// graph.pass("nothing").run(|_| Ok(()));
    /// ```
    pub fn pass<'g>(&'g mut self, name: &str) -> PassBuilder<'g, 'a> {
        PassBuilder { graph: self, name: name.into(), reads: Vec::new(), writes: Vec::new() }
    }

    /// The state to leave a resource in after the last pass, as for showing a picture.
    ///
    /// ```no_run
    /// # fn frame(graph: &mut valkyrie_render::Graph, output: valkyrie_render::ResourceId) {
    /// graph.leave(output, valkyrie_gpu::State::Present);
    /// # }
    /// ```
    pub fn leave(&mut self, resource: ResourceId, state: State) {
        self.leave.push((resource, state));
    }

    /// Whether every pass may do what it declares.
    fn check(&self) -> Result<()> {
        let mut written: Vec<bool> =
            self.resources.iter().map(|r| matches!(r.kind, Kind::Imported(_) | Kind::Previous(_))).collect();
        let unknown = || Error::new("render.unknown_resource", "a resource of another graph", "use this graph's own");
        for pass in &self.passes {
            let mut states: BTreeMap<ResourceId, State> = BTreeMap::new();
            let declared = pass.reads.iter().map(|d| (d, false)).chain(pass.writes.iter().map(|d| (d, true)));
            for (&(id, state), writing) in declared {
                let resource = self.resources.get(id.0).ok_or_else(unknown)?;
                let bad = |message: String, fix: &str| {
                    let message = format!("pass `{}`: {message}", pass.name);
                    Err(Error::new("render.bad_use", message, fix.to_string()))
                };
                let writes = matches!(state, State::Storage | State::Target | State::DepthWrite | State::CopyDest);
                if writes != writing {
                    let fix = "read in ShaderRead, CopySource or Indirect; write in the others";
                    return bad(format!("`{}` is declared in the {state:?} state", resource.name), fix);
                }
                if states.insert(id, state).is_some_and(|before| before != state) {
                    let fix = "declare it once; a write in Storage may also be read";
                    return bad(format!("`{}` is declared in two states", resource.name), fix);
                }
                if writing && matches!(resource.kind, Kind::Previous(_)) {
                    return bad(format!("`{}` is last frame's", resource.name), "write this frame's copy");
                }
            }
            for &(id, _) in &pass.reads {
                if !written[id.0] {
                    let name = &self.resources[id.0].name;
                    let message = format!("pass `{}` reads `{name}`, which no earlier pass writes", pass.name);
                    let fix = "declare the pass that writes it before this one";
                    return Err(Error::new("render.never_written", message, fix));
                }
            }
            for &(id, _) in &pass.writes {
                written[id.0] = true;
            }
        }
        for &(id, _) in &self.leave {
            self.resources.get(id.0).ok_or_else(unknown)?;
        }
        // A lasting texture is found again by its name.
        let mut lasting = BTreeSet::new();
        for resource in &self.resources {
            if matches!(resource.kind, Kind::Current(_)) && !lasting.insert(&resource.name) {
                let message = format!("two lasting textures are named `{}`", resource.name);
                return Err(Error::new("render.bad_use", message, "give each its own name"));
            }
        }
        Ok(())
    }

    /// The first and last pass that uses each resource.
    fn lives(&self) -> Vec<Option<(usize, usize)>> {
        let mut lives: Vec<Option<(usize, usize)>> = vec![None; self.resources.len()];
        for (at, pass) in self.passes.iter().enumerate() {
            for &(id, _) in pass.reads.iter().chain(&pass.writes) {
                let life = lives[id.0].get_or_insert((at, at));
                life.1 = at;
            }
        }
        for &(id, _) in &self.leave {
            if let Some(life) = &mut lives[id.0] {
                life.1 = self.passes.len();
            }
        }
        lives
    }
}

/// A pass being declared.
///
/// ```no_run
/// # fn frame(graph: &mut valkyrie_render::Graph, depth: valkyrie_render::ResourceId, out: valkyrie_render::ResourceId) {
/// use valkyrie_gpu::State;
///
/// graph.pass("shade").reads(depth, State::ShaderRead).writes(out, State::Storage).run(move |pass| Ok(()));
/// # }
/// ```
pub struct PassBuilder<'g, 'a> {
    graph: &'g mut Graph<'a>,
    name: String,
    reads: Vec<(ResourceId, State)>,
    writes: Vec<(ResourceId, State)>,
}

impl<'a> PassBuilder<'_, 'a> {
    /// The pass reads `resource` in `state`: `ShaderRead`, `CopySource` or `Indirect`.
    ///
    /// ```no_run
    /// # fn frame(graph: &mut valkyrie_render::Graph, geometry: valkyrie_render::ResourceId) {
    /// graph.pass("draw").reads(geometry, valkyrie_gpu::State::ShaderRead).run(|_| Ok(()));
    /// # }
    /// ```
    #[must_use]
    pub fn reads(mut self, resource: ResourceId, state: State) -> Self {
        self.reads.push((resource, state));
        self
    }

    /// The pass writes `resource` in `state`: `Storage`, `Target`, `DepthWrite` or `CopyDest`.
    ///
    /// ```no_run
    /// # fn frame(graph: &mut valkyrie_render::Graph, depth: valkyrie_render::ResourceId) {
    /// graph.pass("draw").writes(depth, valkyrie_gpu::State::DepthWrite).run(|_| Ok(()));
    /// # }
    /// ```
    #[must_use]
    pub fn writes(mut self, resource: ResourceId, state: State) -> Self {
        self.writes.push((resource, state));
        self
    }

    /// What the pass does. It is called once, when the graph runs.
    ///
    /// ```
    /// let mut graph = valkyrie_render::Graph::new();
    /// graph.pass("nothing").run(|_| Ok(()));
    /// ```
    pub fn run(self, record: impl FnOnce(&mut PassContext<'_, '_>) -> Result<()> + 'a) {
        let pass = Pass { name: self.name, reads: self.reads, writes: self.writes, record: Box::new(record) };
        self.graph.passes.push(pass);
    }
}

/// What a running pass is given: its commands, and the resources it declared.
///
/// ```no_run
/// # fn pass(pass: &mut valkyrie_render::PassContext, image: valkyrie_render::ResourceId, p: valkyrie_gpu::Pipeline) -> valkyrie_core::Result<()> {
/// let index = pass.storage_index(image)?;
/// pass.commands.dispatch(p, &[index], [1, 1, 1])?;
/// # Ok(())
/// # }
/// ```
pub struct PassContext<'p, 'g> {
    /// What the pass records into.
    pub commands: &'p mut Commands<'g>,
    name: &'p str,
    declared: &'p [(ResourceId, Res)],
    history_valid: bool,
}

impl PassContext<'_, '_> {
    /// The resource behind `id`, if the pass declared it.
    ///
    /// ```no_run
    /// # fn pass(pass: &valkyrie_render::PassContext, id: valkyrie_render::ResourceId) -> valkyrie_core::Result<()> {
    /// let resource = pass.resource(id)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn resource(&self, id: ResourceId) -> Result<Res> {
        self.declared.iter().find(|d| d.0 == id).map(|d| d.1).ok_or_else(|| {
            let message = format!("pass `{}` asks for a resource it did not declare", self.name);
            Error::new("render.undeclared", message, "declare it with `reads` or `writes`")
        })
    }

    fn wrong_kind(&self, wanted: &str) -> Error {
        let message = format!("pass `{}` asks for a {wanted} that is something else", self.name);
        Error::new("render.bad_use", message, "ask for what was declared")
    }

    /// A declared texture, as for a raster pass's targets.
    ///
    /// ```no_run
    /// # fn pass(pass: &valkyrie_render::PassContext, id: valkyrie_render::ResourceId) -> valkyrie_core::Result<()> {
    /// let texture = pass.texture(id)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn texture(&self, id: ResourceId) -> Result<Texture> {
        match self.resource(id)? {
            Res::Texture(texture) => Ok(texture),
            _ => Err(self.wrong_kind("texture")),
        }
    }

    /// A declared buffer.
    ///
    /// ```no_run
    /// # fn pass(pass: &valkyrie_render::PassContext, id: valkyrie_render::ResourceId) -> valkyrie_core::Result<()> {
    /// let buffer = pass.buffer(id)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn buffer(&self, id: ResourceId) -> Result<Buffer> {
        match self.resource(id)? {
            Res::Buffer(buffer) => Ok(buffer),
            _ => Err(self.wrong_kind("buffer")),
        }
    }

    /// A declared ray tracing structure.
    ///
    /// ```no_run
    /// # fn pass(pass: &valkyrie_render::PassContext, id: valkyrie_render::ResourceId) -> valkyrie_core::Result<()> {
    /// let scene = pass.accel(id)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn accel(&self, id: ResourceId) -> Result<Accel> {
        match self.resource(id)? {
            Res::Accel(accel) => Ok(accel),
            _ => Err(self.wrong_kind("structure")),
        }
    }

    /// The number by which shaders read a declared resource.
    ///
    /// ```no_run
    /// # fn pass(pass: &valkyrie_render::PassContext, id: valkyrie_render::ResourceId) -> valkyrie_core::Result<()> {
    /// let number = pass.read_index(id)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn read_index(&self, id: ResourceId) -> Result<u32> {
        self.commands.read_index(self.resource(id)?)
    }

    /// The number by which shaders write a declared resource.
    ///
    /// ```no_run
    /// # fn pass(pass: &valkyrie_render::PassContext, id: valkyrie_render::ResourceId) -> valkyrie_core::Result<()> {
    /// let number = pass.storage_index(id)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn storage_index(&self, id: ResourceId) -> Result<u32> {
        self.commands.storage_index(self.resource(id)?)
    }

    /// Whether last frame's copies of the lasting textures hold what that frame wrote. Not on
    /// the first frame, after a change of size, or after [`Executor::reset_history`].
    ///
    /// ```no_run
    /// # fn pass(pass: &valkyrie_render::PassContext) {
    /// let weight = if pass.history_valid() { 0.9 } else { 0.0 };
    /// # }
    /// ```
    pub fn history_valid(&self) -> bool {
        self.history_valid
    }
}

/// One pass of the graph that last ran.
///
/// ```no_run
/// # fn show(pass: &valkyrie_render::PassReport) {
/// println!("{} {:?} ms", pass.name, pass.milliseconds);
/// # }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct PassReport {
    /// Its name.
    pub name: String,
    /// What it read.
    pub reads: Vec<String>,
    /// What it wrote.
    pub writes: Vec<String>,
    /// Time on the card, from a frame or two before; none until one has finished.
    pub milliseconds: Option<f64>,
    /// Bytes of the frame's own textures and buffers alive while it ran.
    pub bytes: u64,
}

/// What the graph that last ran looked like.
///
/// ```no_run
/// # fn show(executor: &valkyrie_render::Executor) {
/// print!("{}", executor.report().to_text());
/// # }
/// ```
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// The passes in the order they ran.
    pub passes: Vec<PassReport>,
    /// Bytes set aside for the frame's own textures.
    pub texture_bytes: u64,
    /// Bytes they would take with a place each.
    pub unshared_bytes: u64,
}

impl Report {
    /// A table of the passes.
    ///
    /// ```
    /// assert!(valkyrie_render::Report::default().to_text().starts_with("pass"));
    /// ```
    pub fn to_text(&self) -> String {
        let mut text = String::from("pass                      ms      MiB  reads -> writes\n");
        for pass in &self.passes {
            let time = pass.milliseconds.map_or_else(|| "-".into(), |ms| format!("{ms:.3}"));
            let mib = pass.bytes as f64 / 1_048_576.0;
            let (reads, writes) = (pass.reads.join(", "), pass.writes.join(", "));
            let _ = writeln!(text, "{:<22} {time:>7} {mib:>8.1}  {reads} -> {writes}", pass.name);
        }
        let mib = |bytes: u64| bytes as f64 / 1_048_576.0;
        let (shared, unshared) = (mib(self.texture_bytes), mib(self.unshared_bytes));
        let _ = writeln!(text, "the frame's textures take {shared:.1} MiB; {unshared:.1} MiB without sharing");
        text
    }

    /// A picture of the passes: each resource a column, each pass a row, green where it
    /// reads and red where it writes.
    ///
    /// ```
    /// assert!(valkyrie_render::Report::default().to_svg().starts_with("<svg"));
    /// ```
    pub fn to_svg(&self) -> String {
        let mut names: Vec<&str> = Vec::new();
        for pass in &self.passes {
            for name in pass.reads.iter().chain(&pass.writes) {
                if !names.contains(&name.as_str()) {
                    names.push(name);
                }
            }
        }
        let (left, top, cell) = (220, 160, 24);
        let (width, height) = (left + cell * names.len() + 120, top + cell * self.passes.len() + 20);
        let safe = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let mut svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
             font-family=\"sans-serif\" font-size=\"12\">\n"
        );
        for (column, name) in names.iter().enumerate() {
            let x = left + cell * column + cell / 2;
            let _ = writeln!(svg, "<text transform=\"translate({x},{}) rotate(-60)\">{}</text>", top - 6, safe(name));
        }
        for (row, pass) in self.passes.iter().enumerate() {
            let y = top + cell * row;
            let _ = writeln!(svg, "<text x=\"8\" y=\"{}\">{}</text>", y + 16, safe(&pass.name));
            for (uses, colour) in [(&pass.reads, "#4a9"), (&pass.writes, "#d65")] {
                for name in uses {
                    let column = names.iter().position(|n| n == name).expect("collected above");
                    let x = left + cell * column + 2;
                    let _ =
                        writeln!(svg, "<rect x=\"{x}\" y=\"{}\" width=\"20\" height=\"20\" fill=\"{colour}\"/>", y + 2);
                }
            }
        }
        svg.push_str("</svg>\n");
        svg
    }
}

struct Transient {
    heap: Option<Heap>,
    textures: Vec<Texture>,
    /// What these were made for.
    made_for: Vec<(TextureDesc, usize, usize)>,
    shared: bool,
}

struct History {
    desc: TextureDesc,
    textures: [Texture; 2],
    /// Which of the two this frame writes.
    now: usize,
    valid: bool,
}

/// Runs graphs, and keeps what they can use again: the frames' textures and buffers, and the
/// textures that last.
///
/// ```no_run
/// use valkyrie_render::{Executor, Graph};
///
/// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// let mut executor = Executor::new();
/// gpu.begin_frame()?;
/// executor.run(&mut gpu, Graph::new())?;
/// gpu.end_frame()?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Executor {
    sharing: bool,
    transient: Option<Transient>,
    /// By name, size, stride and how many of those came before in the same graph.
    buffers: BTreeMap<(String, u64, u32, usize), Buffer>,
    histories: BTreeMap<String, History>,
    report: Report,
}

impl Default for Executor {
    fn default() -> Self {
        Executor::new()
    }
}

impl Executor {
    /// An executor that lets textures share memory.
    ///
    /// ```
    /// let executor = valkyrie_render::Executor::new();
    /// ```
    pub fn new() -> Executor {
        Executor {
            sharing: true,
            transient: None,
            buffers: BTreeMap::new(),
            histories: BTreeMap::new(),
            report: Report::default(),
        }
    }

    /// Switches the sharing of memory off, to find out whether a fault comes from it.
    ///
    /// ```
    /// valkyrie_render::Executor::new().set_memory_sharing(false);
    /// ```
    pub fn set_memory_sharing(&mut self, sharing: bool) {
        self.sharing = sharing;
    }

    /// Says that last frame's textures show another view, as after the camera jumped.
    ///
    /// ```
    /// valkyrie_render::Executor::new().reset_history();
    /// ```
    pub fn reset_history(&mut self) {
        for history in self.histories.values_mut() {
            history.valid = false;
        }
    }

    /// What the last graph that ran looked like.
    ///
    /// ```
    /// assert!(valkyrie_render::Executor::new().report().passes.is_empty());
    /// ```
    pub fn report(&self) -> &Report {
        &self.report
    }

    /// Frees all that was kept.
    ///
    /// ```no_run
    /// # fn done(executor: &mut valkyrie_render::Executor, gpu: &mut valkyrie_gpu::Gpu) -> valkyrie_core::Result<()> {
    /// executor.release(gpu)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn release(&mut self, gpu: &mut Gpu) -> Result<()> {
        self.drop_transient(gpu)?;
        for buffer in std::mem::take(&mut self.buffers).into_values() {
            gpu.destroy_buffer(buffer)?;
        }
        for history in std::mem::take(&mut self.histories).into_values() {
            for texture in history.textures {
                gpu.destroy_texture(texture)?;
            }
        }
        Ok(())
    }

    fn drop_transient(&mut self, gpu: &mut Gpu) -> Result<()> {
        if let Some(old) = self.transient.take() {
            for texture in old.textures {
                gpu.destroy_texture(texture)?;
            }
            if let Some(heap) = old.heap {
                gpu.destroy_heap(heap)?;
            }
        }
        Ok(())
    }

    /// Makes the frame's textures, or keeps those of the frame before when nothing changed.
    fn textures(&mut self, gpu: &mut Gpu, wanted: Vec<(TextureDesc, usize, usize)>) -> Result<()> {
        if self.transient.as_ref().is_some_and(|t| t.made_for == wanted && t.shared == self.sharing) {
            return Ok(());
        }
        self.drop_transient(gpu)?;
        let mut wants = Vec::with_capacity(wanted.len());
        for (desc, first, last) in &wanted {
            let (bytes, align) = gpu.texture_memory(desc)?;
            wants.push(Want { bytes, align, first: *first, last: *last });
        }
        let unshared: u64 = wants.iter().map(|w| w.bytes).sum();
        let mut made = Transient { heap: None, textures: Vec::new(), made_for: Vec::new(), shared: self.sharing };
        let mut set_aside = unshared;
        if self.sharing && !wanted.is_empty() {
            let (places, total) = place(&wants);
            let heap = gpu.create_heap(total)?;
            for ((desc, _, _), &at) in wanted.iter().zip(&places) {
                made.textures.push(gpu.create_texture_in(heap, at, desc)?);
            }
            made.heap = Some(heap);
            set_aside = total;
        } else {
            for (desc, _, _) in &wanted {
                made.textures.push(gpu.create_texture(desc)?);
            }
        }
        made.made_for = wanted;
        self.transient = Some(made);
        self.report.texture_bytes = set_aside;
        self.report.unshared_bytes = unshared;
        Ok(())
    }

    fn history(&mut self, gpu: &mut Gpu, desc: &TextureDesc) -> Result<()> {
        if self.histories.get(&desc.name).is_some_and(|h| h.desc == *desc) {
            return Ok(());
        }
        if let Some(old) = self.histories.remove(&desc.name) {
            for texture in old.textures {
                gpu.destroy_texture(texture)?;
            }
        }
        let textures = [gpu.create_texture(desc)?, gpu.create_texture(desc)?];
        self.histories.insert(desc.name.clone(), History { desc: desc.clone(), textures, now: 0, valid: false });
        Ok(())
    }

    /// Records the graph's passes into the frame that is open, each preceded by the barriers
    /// its declarations call for.
    ///
    /// ```no_run
    /// # fn frame(executor: &mut valkyrie_render::Executor, gpu: &mut valkyrie_gpu::Gpu, graph: valkyrie_render::Graph) -> valkyrie_core::Result<()> {
    /// gpu.begin_frame()?;
    /// executor.run(gpu, graph)?;
    /// gpu.end_frame()?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn run(&mut self, gpu: &mut Gpu, graph: Graph<'_>) -> Result<()> {
        graph.check()?;
        let lives = graph.lives();

        let mut wanted = Vec::new();
        let mut slot_of = vec![None; graph.resources.len()];
        for (at, resource) in graph.resources.iter().enumerate() {
            if let (Kind::Texture(desc), Some((first, last))) = (&resource.kind, lives[at]) {
                slot_of[at] = Some(wanted.len());
                wanted.push((desc.clone(), first, last));
            }
        }
        self.textures(gpu, wanted)?;

        let mut live_buffers = BTreeMap::new();
        let mut handles: Vec<Option<Res>> = Vec::with_capacity(graph.resources.len());
        let mut sizes: Vec<u64> = Vec::with_capacity(graph.resources.len());
        let mut histories = Vec::new();
        for (at, resource) in graph.resources.iter().enumerate() {
            let mut size = 0;
            let handle = match &resource.kind {
                Kind::Imported(res) => Some(*res),
                Kind::Texture(desc) => match slot_of[at] {
                    Some(slot) => {
                        size = gpu.texture_memory(desc)?.0;
                        Some(self.transient.as_ref().expect("made above").textures[slot].into())
                    }
                    None => None,
                },
                Kind::Buffer(desc) => {
                    size = desc.bytes;
                    let mut key = (desc.name.clone(), desc.bytes, desc.stride, 0);
                    while live_buffers.contains_key(&key) {
                        key.3 += 1;
                    }
                    let buffer = match self.buffers.remove(&key) {
                        Some(buffer) => buffer,
                        None => gpu.create_buffer(desc)?,
                    };
                    live_buffers.insert(key, buffer);
                    Some(buffer.into())
                }
                Kind::Previous(desc) => {
                    self.history(gpu, desc)?;
                    let history = &self.histories[&desc.name];
                    Some(history.textures[1 - history.now].into())
                }
                Kind::Current(desc) => {
                    self.history(gpu, desc)?;
                    let written = graph.passes.iter().any(|p| p.writes.iter().any(|w| w.0.0 == at));
                    histories.push((desc.name.clone(), written));
                    let history = &self.histories[&desc.name];
                    Some(history.textures[history.now].into())
                }
            };
            handles.push(handle);
            sizes.push(size);
        }
        // Buffers that no pass of this frame asked for.
        for unused in std::mem::replace(&mut self.buffers, live_buffers).into_values() {
            gpu.destroy_buffer(unused)?;
        }
        // What this graph leaves out holds an older picture by the time it is used again.
        for (name, history) in &mut self.histories {
            history.valid &= histories.iter().any(|(used, _)| used == name);
        }
        let history_valid = histories.iter().all(|(name, _)| self.histories[name].valid);

        let times: Vec<_> = gpu.pass_times().to_vec();
        let mut report: Vec<PassReport> = Vec::with_capacity(graph.passes.len());
        for (at, pass) in graph.passes.into_iter().enumerate() {
            let transient = self.transient.as_ref().expect("made above");
            for (resource, life) in lives.iter().enumerate() {
                // A texture placed in shared memory is made its own before its first use.
                if let (Some(slot), Some((first, _))) = (slot_of[resource], life)
                    && *first == at
                    && transient.heap.is_some()
                {
                    gpu.activate(transient.textures[slot])?;
                }
            }
            let mut declared = Vec::new();
            for &(id, state) in pass.reads.iter().chain(&pass.writes) {
                let handle = handles[id.0].expect("a used resource was made");
                gpu.transition(handle, state)?;
                declared.push((id, handle));
            }
            let name = pass.name.as_str();
            let record = pass.record;
            gpu.pass(name, |commands| record(&mut PassContext { commands, name, declared: &declared, history_valid }))?;
            let named = |list: &[(ResourceId, State)]| {
                list.iter().map(|d| graph.resources[d.0.0].name.clone()).collect::<Vec<_>>()
            };
            let alive = |i: usize| lives[i].is_some_and(|(first, last)| first <= at && at <= last);
            report.push(PassReport {
                name: pass.name.clone(),
                reads: named(&pass.reads),
                writes: named(&pass.writes),
                milliseconds: {
                    // Passes may share a name: the same one of them as before.
                    let nth = report.iter().filter(|p| p.name == pass.name).count();
                    times.iter().filter(|t| t.name == pass.name).nth(nth).map(|t| t.milliseconds)
                },
                bytes: (0..sizes.len()).filter(|&i| alive(i)).map(|i| sizes[i]).sum(),
            });
        }
        for (id, state) in graph.leave {
            if let Some(handle) = handles[id.0] {
                gpu.transition(handle, state)?;
            }
        }
        for (name, written) in histories {
            let history = self.histories.get_mut(&name).expect("made above");
            // One that nothing wrote this frame holds an older picture.
            if written {
                history.now = 1 - history.now;
            }
            history.valid = written;
        }
        self.report.passes = report;
        Ok(())
    }
}
