//! What a pass can do: compute, draw with mesh shaders, and build the structures rays go
//! through. The states the resources are in are set by whoever records the frame.

use crate::desc::State;
use crate::device::Gpu;
use crate::pipeline::{CONSTANTS, Pipeline};
use crate::resource::{Accel, AccelInstance, Res, Texture};
use valkyrie_core::{Error, Result};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;

/// The commands of one pass, given by [`Gpu::pass`].
///
/// ```no_run
/// use valkyrie_gpu::{Profile, Shaders};
///
/// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// let code = Shaders::new("shaders")?.compile("a.hlsl", "main", Profile::Compute)?;
/// let pipeline = gpu.compute_pipeline("a", &code)?;
/// gpu.begin_frame()?;
/// gpu.pass("a", |commands| commands.dispatch(pipeline, &[7], [1, 1, 1]))?;
/// gpu.end_frame()?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Commands<'a> {
    pub(crate) gpu: &'a mut Gpu,
}

/// Where a pass draws.
///
/// ```no_run
/// use valkyrie_gpu::{Format, RasterPass, State, TextureDesc};
///
/// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// let depth = gpu.create_texture(&TextureDesc::new("depth", 64, 64, Format::Depth32).target())?;
/// gpu.begin_frame()?;
/// gpu.transition(depth, State::DepthWrite)?;
/// gpu.pass("clear", |commands| commands.targets(&RasterPass { depth: Some(depth), clear: true, ..Default::default() }))?;
/// gpu.end_frame()?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct RasterPass {
    /// The textures drawn into, in the order of the pipeline's formats, all of one size.
    pub targets: Vec<Texture>,
    /// The depth buffer.
    pub depth: Option<Texture>,
    /// Clear them first: colours to zero, depth to 0, which is the far end.
    pub clear: bool,
}

pub(crate) fn triangle_inputs(
    geometry: &D3D12_RAYTRACING_GEOMETRY_DESC,
) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
        Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE,
        NumDescs: 1,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: geometry },
    }
}

pub(crate) fn instance_inputs(at: u64, count: u32) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE,
        NumDescs: count,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: at },
    }
}

fn wrong_state(name: &str, wanted: State) -> Error {
    let message = format!("`{name}` is drawn into without being in the {wanted:?} state");
    Error::new("gpu.wrong_state", message, "call `transition` before the pass")
}

impl Commands<'_> {
    /// The number by which shaders read a buffer, texture or scene; see [`Gpu::read_index`].
    ///
    /// ```no_run
    /// # fn pass(commands: &mut valkyrie_gpu::Commands, b: valkyrie_gpu::Buffer) -> valkyrie_core::Result<()> {
    /// let number = commands.read_index(b)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn read_index(&self, of: impl Into<Res>) -> Result<u32> {
        self.gpu.read_index(of)
    }

    /// The number by which shaders write a buffer or texture; see [`Gpu::storage_index`].
    ///
    /// ```no_run
    /// # fn pass(commands: &mut valkyrie_gpu::Commands, b: valkyrie_gpu::Buffer) -> valkyrie_core::Result<()> {
    /// let number = commands.storage_index(b)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn storage_index(&self, of: impl Into<Res>) -> Result<u32> {
        self.gpu.storage_index(of)
    }

    fn constants(constants: &[u32]) -> Result<()> {
        if constants.len() > CONSTANTS {
            let message = format!("{} root constants are more than the {CONSTANTS} there is room for", constants.len());
            return Err(Error::new("gpu.too_many_constants", message, "put the rest in a buffer and give its index"));
        }
        Ok(())
    }

    fn groups(groups: [u32; 3], most_in_all: u64) -> Result<()> {
        let all = groups.iter().map(|&g| u64::from(g)).product::<u64>();
        if groups.iter().any(|&g| g > 65_535) || all > most_in_all {
            let message = format!("{groups:?} groups are more than the card takes at once");
            return Err(Error::new("gpu.too_many_groups", message, "split the work into more dispatches"));
        }
        Ok(())
    }

    /// Runs a compute shader in `groups` groups, with `constants` in `b0`.
    ///
    /// ```no_run
    /// # fn pass(commands: &mut valkyrie_gpu::Commands, pipeline: valkyrie_gpu::Pipeline) -> valkyrie_core::Result<()> {
    /// commands.dispatch(pipeline, &[0, 1280, 720], [160, 90, 1])?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn dispatch(&mut self, pipeline: Pipeline, constants: &[u32], groups: [u32; 3]) -> Result<()> {
        Self::constants(constants)?;
        Self::groups(groups, u64::MAX)?;
        let state = self.gpu.pipeline(pipeline, false)?;
        let list = &self.gpu.list;
        // SAFETY: the pipeline and root signature are alive and the constants fit them.
        unsafe {
            list.SetPipelineState(state);
            if !constants.is_empty() {
                list.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            }
            list.Dispatch(groups[0], groups[1], groups[2]);
        }
        Ok(())
    }

    /// Sets what the following draws of this pass go into, and the view to the whole of it.
    ///
    /// ```no_run
    /// # fn pass(commands: &mut valkyrie_gpu::Commands, ids: valkyrie_gpu::Texture) -> valkyrie_core::Result<()> {
    /// commands.targets(&valkyrie_gpu::RasterPass { targets: vec![ids], clear: true, depth: None })?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn targets(&mut self, pass: &RasterPass) -> Result<()> {
        let mut views = Vec::with_capacity(pass.targets.len());
        let mut size = None;
        for &target in &pass.targets {
            let slot = self.gpu.resources.texture(target)?;
            if slot.state != State::Target {
                return Err(wrong_state(&slot.desc.name, State::Target));
            }
            let at = slot.target.ok_or_else(|| wrong_state(&slot.desc.name, State::Target))?;
            views.push(self.gpu.resources.targets.cpu(at));
            size = Some((slot.desc.width, slot.desc.height));
        }
        let mut depth = None;
        if let Some(buffer) = pass.depth {
            let slot = self.gpu.resources.texture(buffer)?;
            if slot.state != State::DepthWrite {
                return Err(wrong_state(&slot.desc.name, State::DepthWrite));
            }
            let at = slot.target.ok_or_else(|| wrong_state(&slot.desc.name, State::DepthWrite))?;
            depth = Some(self.gpu.resources.depths.cpu(at));
            size = Some((slot.desc.width, slot.desc.height));
        }
        let Some((width, height)) = size else {
            return Err(Error::new("gpu.no_targets", "a raster pass draws into nothing", "name a target or depth"));
        };
        let list = &self.gpu.list;
        let view = D3D12_VIEWPORT { Width: width as f32, Height: height as f32, MaxDepth: 1.0, ..Default::default() };
        let scissor = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
        // SAFETY: the views are those of live textures, in the states checked above.
        unsafe {
            list.RSSetViewports(&[view]);
            list.RSSetScissorRects(&[scissor]);
            list.OMSetRenderTargets(
                views.len() as u32,
                (!views.is_empty()).then_some(views.as_ptr()),
                false,
                depth.as_ref().map(std::ptr::from_ref),
            );
            if pass.clear {
                for &view in &views {
                    list.ClearRenderTargetView(view, &[0.0; 4], None);
                }
                if let Some(view) = depth {
                    list.ClearDepthStencilView(view, D3D12_CLEAR_FLAG_DEPTH, 0.0, 0, None);
                }
            }
        }
        Ok(())
    }

    /// Runs a mesh shader pipeline in `groups` groups, after [`Commands::targets`].
    ///
    /// ```no_run
    /// # fn pass(commands: &mut valkyrie_gpu::Commands, pipeline: valkyrie_gpu::Pipeline) -> valkyrie_core::Result<()> {
    /// commands.draw_mesh(pipeline, &[0], [64, 1, 1])?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn draw_mesh(&mut self, pipeline: Pipeline, constants: &[u32], groups: [u32; 3]) -> Result<()> {
        Self::constants(constants)?;
        Self::groups(groups, 1 << 22)?;
        let state = self.gpu.pipeline(pipeline, true)?;
        let list = &self.gpu.list;
        // SAFETY: as in `dispatch`.
        unsafe {
            list.SetPipelineState(state);
            if !constants.is_empty() {
                list.SetGraphicsRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            }
            list.DispatchMesh(groups[0], groups[1], groups[2]);
        }
        Ok(())
    }

    /// Builds a structure of triangles from its buffers, which are to be in the
    /// [`State::ShaderRead`] state.
    ///
    /// ```no_run
    /// # fn pass(commands: &mut valkyrie_gpu::Commands, shape: valkyrie_gpu::Accel) -> valkyrie_core::Result<()> {
    /// commands.build_triangles(shape)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build_triangles(&mut self, accel: Accel) -> Result<()> {
        let slot = self.gpu.resources.accel(accel)?;
        let Some(triangles) = slot.triangles else {
            let message = "this structure is of instances";
            return Err(Error::new("gpu.bad_triangles", message, "use `build_instances`"));
        };
        let geometry = self.gpu.geometry(&triangles)?;
        let slot = self.gpu.resources.accel_mut(accel)?;
        if !std::mem::replace(&mut slot.built, true) {
            self.gpu.journal.built.push(accel);
        }
        // SAFETY: plain queries of live buffers.
        let (result, scratch) = unsafe { (slot.result.GetGPUVirtualAddress(), slot.scratch.GetGPUVirtualAddress()) };
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: result,
            Inputs: triangle_inputs(&geometry),
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: scratch,
        };
        // SAFETY: the buffers are alive until the list has run.
        unsafe { self.gpu.list.BuildRaytracingAccelerationStructure(&desc, None) };
        self.gpu.wait_for_writes()
    }

    /// Places the shapes and builds the structure that rays are traced through. Every shape
    /// must have been built.
    ///
    /// ```no_run
    /// use valkyrie_gpu::AccelInstance;
    ///
    /// # fn pass(commands: &mut valkyrie_gpu::Commands, scene: valkyrie_gpu::Accel, shape: valkyrie_gpu::Accel) -> valkyrie_core::Result<()> {
    /// let transform = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
    /// commands.build_instances(scene, &[AccelInstance { shape, transform, id: 0, mask: 0xff, holes: false }])?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn build_instances(&mut self, scene: Accel, instances: &[AccelInstance]) -> Result<()> {
        let bad = |message: &str| {
            let fix = "give a structure of instances, built shapes and no more than there is room for";
            Error::new("gpu.bad_instances", message.to_string(), fix)
        };
        let mut descs = Vec::with_capacity(instances.len());
        for instance in instances {
            let shape = self.gpu.resources.accel(instance.shape)?;
            if shape.triangles.is_none() || !shape.built || instance.id >= 1 << 24 {
                return Err(bad("a shape is not built, is no structure of triangles, or its id is too large"));
            }
            let mut transform = [0.0; 12];
            transform.copy_from_slice(instance.transform.as_flattened());
            descs.push(D3D12_RAYTRACING_INSTANCE_DESC {
                Transform: transform,
                _bitfield1: instance.id | (u32::from(instance.mask) << 24),
                _bitfield2: if instance.holes {
                    (D3D12_RAYTRACING_INSTANCE_FLAG_FORCE_NON_OPAQUE.0 as u32) << 24
                } else {
                    0
                },
                // SAFETY: a plain query of a live buffer.
                AccelerationStructure: unsafe { shape.result.GetGPUVirtualAddress() },
            });
        }
        let slot = self.gpu.resources.accel(scene)?;
        let Some(room) = slot.instances else {
            return Err(bad("this structure is of triangles"));
        };
        if descs.len() > room as usize {
            return Err(bad("more instances than the structure has room for"));
        }
        // From the frame's upload space, so that two builds in one frame each keep their own.
        let bytes = (descs.len() * size_of::<D3D12_RAYTRACING_INSTANCE_DESC>()) as u64;
        let start = self.gpu.upload_room(bytes, u64::from(D3D12_RAYTRACING_INSTANCE_DESCS_BYTE_ALIGNMENT))?;
        let frame = &self.gpu.slots[self.gpu.recording.expect("`upload_room` checked")];
        // SAFETY: the room was reserved within the mapped upload buffer.
        let at = unsafe {
            std::ptr::copy_nonoverlapping(descs.as_ptr(), frame.upload_at.add(start as usize).cast(), descs.len());
            frame.upload.GetGPUVirtualAddress() + start
        };
        let slot = self.gpu.resources.accel_mut(scene)?;
        // SAFETY: plain queries of live buffers.
        let (result, scratch) = unsafe { (slot.result.GetGPUVirtualAddress(), slot.scratch.GetGPUVirtualAddress()) };
        // Neighbours are mostly of one shape, and a set of tens of thousands of them is slow to make.
        slot.shapes.clear();
        let mut last = None;
        for instance in instances {
            if last.replace(instance.shape) != Some(instance.shape) {
                slot.shapes.insert(instance.shape);
            }
        }
        if !std::mem::replace(&mut slot.built, true) {
            self.gpu.journal.built.push(scene);
        }
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: result,
            Inputs: instance_inputs(at, descs.len() as u32),
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: scratch,
        };
        self.gpu.wait_for_writes()?;
        // SAFETY: the buffers are alive until the list has run.
        unsafe { self.gpu.list.BuildRaytracingAccelerationStructure(&desc, None) };
        self.gpu.wait_for_writes()
    }
}

impl Gpu {
    /// Makes what follows wait for every earlier write by a shader or a build.
    pub(crate) fn wait_for_writes(&mut self) -> Result<()> {
        let barrier = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
        // SAFETY: a barrier that names no resource is about all of them.
        unsafe { self.list.ResourceBarrier(&[barrier]) };
        Ok(())
    }
}
