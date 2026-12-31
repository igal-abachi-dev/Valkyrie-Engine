//! The one root signature and the pipelines made against it. Shaders take up to 32 numbers as
//! root constants and reach everything else through the heap by index.

use crate::desc::{Cull, MeshPipelineDesc};
use crate::device::{Gpu, failed};
use crate::resource::format;
use valkyrie_core::{Error, Result};
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

/// Numbers a shader is given directly.
pub(crate) const CONSTANTS: usize = 32;

/// A compiled way of running shaders. Stays valid through [`Gpu::replace_pipeline`].
///
/// ```no_run
/// use valkyrie_gpu::{Profile, Shaders};
///
/// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// let code = Shaders::new("shaders")?.compile("clear.hlsl", "main", Profile::Compute)?;
/// let clear = gpu.compute_pipeline("clear", &code)?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pipeline {
    pub(crate) at: u32,
    pub(crate) mesh: bool,
}

/// The layout every shader is compiled against: constants in `b0` and three fixed samplers,
/// `s0` smooth and repeating, `s1` smooth and clamped, `s2` nearest and clamped.
pub(crate) fn root_signature(device: &ID3D12Device5) -> Result<ID3D12RootSignature> {
    let constants = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: CONSTANTS as u32 },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let sampler = |register: u32, filter: D3D12_FILTER, mode: D3D12_TEXTURE_ADDRESS_MODE| D3D12_STATIC_SAMPLER_DESC {
        Filter: filter,
        AddressU: mode,
        AddressV: mode,
        AddressW: mode,
        MaxAnisotropy: 8,
        ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        MaxLOD: f32::MAX,
        ShaderRegister: register,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        ..Default::default()
    };
    let samplers = [
        sampler(0, D3D12_FILTER_ANISOTROPIC, D3D12_TEXTURE_ADDRESS_MODE_WRAP),
        sampler(1, D3D12_FILTER_MIN_MAG_MIP_LINEAR, D3D12_TEXTURE_ADDRESS_MODE_CLAMP),
        sampler(2, D3D12_FILTER_MIN_MAG_MIP_POINT, D3D12_TEXTURE_ADDRESS_MODE_CLAMP),
    ];
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: 1,
        pParameters: &constants,
        NumStaticSamplers: samplers.len() as u32,
        pStaticSamplers: samplers.as_ptr(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED,
    };
    let mut blob: Option<ID3DBlob> = None;
    // SAFETY: the description and what it points to live through the call.
    unsafe { D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None) }
        .map_err(|e| failed("the root signature", e))?;
    let blob = blob.expect("made above");
    // SAFETY: the blob owns that many bytes.
    unsafe {
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        device.CreateRootSignature(0, bytes)
    }
    .map_err(|e| failed("the root signature", e))
}

/// One part of a pipeline's description; each starts at a multiple of the pointer size.
#[repr(C, align(8))]
struct Part<T> {
    kind: D3D12_PIPELINE_STATE_SUBOBJECT_TYPE,
    value: T,
}

#[repr(C)]
struct MeshStream {
    root: Part<*mut std::ffi::c_void>,
    amplify: Part<D3D12_SHADER_BYTECODE>,
    mesh: Part<D3D12_SHADER_BYTECODE>,
    pixel: Part<D3D12_SHADER_BYTECODE>,
    raster: Part<D3D12_RASTERIZER_DESC>,
    depth: Part<D3D12_DEPTH_STENCIL_DESC>,
    blend: Part<D3D12_BLEND_DESC>,
    targets: Part<D3D12_RT_FORMAT_ARRAY>,
    depth_format: Part<DXGI_FORMAT>,
    samples: Part<DXGI_SAMPLE_DESC>,
    mask: Part<u32>,
}

fn part<T>(kind: D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, value: T) -> Part<T> {
    Part { kind, value }
}

/// No shader is a null pointer: DirectX reads whatever another pointer names, even of length 0.
fn code(bytes: &[u8]) -> D3D12_SHADER_BYTECODE {
    let start = if bytes.is_empty() { std::ptr::null() } else { bytes.as_ptr().cast() };
    D3D12_SHADER_BYTECODE { pShaderBytecode: start, BytecodeLength: bytes.len() }
}

impl Gpu {
    /// A pipeline that runs a compute shader.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Profile, Shaders};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let code = Shaders::new("shaders")?.compile("clear.hlsl", "main", Profile::Compute)?;
    /// let clear = gpu.compute_pipeline("clear", &code)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn compute_pipeline(&mut self, name: &str, shader: &[u8]) -> Result<Pipeline> {
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            // SAFETY: borrowed for the call without taking a reference, so nothing to release.
            pRootSignature: unsafe { std::mem::transmute_copy(&self.root) },
            CS: code(shader),
            ..Default::default()
        };
        // SAFETY: the description and the shader live through the call.
        let state: ID3D12PipelineState = unsafe { self.device.CreateComputePipelineState(&desc) }
            .map_err(|e| failed(&format!("the pipeline `{name}`"), e))?;
        Ok(self.add_pipeline(state, false))
    }

    /// A pipeline that draws with mesh shaders.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Format, MeshPipelineDesc, Profile, Shaders};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let shaders = Shaders::new("shaders")?;
    /// let desc = MeshPipelineDesc {
    ///     name: "visibility".into(),
    ///     mesh: shaders.compile("city.hlsl", "mesh", Profile::Mesh)?,
    ///     pixel: Some(shaders.compile("city.hlsl", "pixel", Profile::Pixel)?),
    ///     targets: vec![Format::Rg32Uint],
    ///     depth: Some(Format::Depth32),
    ///     ..MeshPipelineDesc::default()
    /// };
    /// let visibility = gpu.mesh_pipeline(&desc)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn mesh_pipeline(&mut self, desc: &MeshPipelineDesc) -> Result<Pipeline> {
        if desc.targets.len() > 8 || desc.depth.is_some_and(|d| !d.is_depth()) {
            let message = format!("`{}` has too many targets or a depth format that is none", desc.name);
            return Err(Error::new("gpu.bad_pipeline", message, "use at most 8 targets and Depth32"));
        }
        let mut targets = D3D12_RT_FORMAT_ARRAY { NumRenderTargets: desc.targets.len() as u32, ..Default::default() };
        let mut blend = D3D12_BLEND_DESC::default();
        for (at, target) in desc.targets.iter().enumerate() {
            targets.RTFormats[at] = format(*target);
            blend.RenderTarget[at].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
        }
        let raster = D3D12_RASTERIZER_DESC {
            FillMode: if desc.wireframe { D3D12_FILL_MODE_WIREFRAME } else { D3D12_FILL_MODE_SOLID },
            CullMode: match desc.cull {
                Cull::None => D3D12_CULL_MODE_NONE,
                Cull::Back => D3D12_CULL_MODE_BACK,
            },
            FrontCounterClockwise: true.into(),
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        let depth = D3D12_DEPTH_STENCIL_DESC {
            DepthEnable: desc.depth.is_some().into(),
            DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
            // Depth is reversed: nearer is greater.
            DepthFunc: D3D12_COMPARISON_FUNC_GREATER,
            ..Default::default()
        };
        let empty: &[u8] = &[];
        let stream = MeshStream {
            // SAFETY: the pointer of the live root signature, only read by the call.
            root: part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, unsafe {
                std::mem::transmute_copy(&self.root)
            }),
            amplify: part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_AS, code(desc.amplify.as_deref().unwrap_or(empty))),
            mesh: part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, code(&desc.mesh)),
            pixel: part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, code(desc.pixel.as_deref().unwrap_or(empty))),
            raster: part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, raster),
            depth: part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL, depth),
            blend: part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, blend),
            targets: part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, targets),
            depth_format: part(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT,
                desc.depth.map_or(DXGI_FORMAT_UNKNOWN, format),
            ),
            samples: part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }),
            mask: part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, u32::MAX),
        };
        let described = D3D12_PIPELINE_STATE_STREAM_DESC {
            SizeInBytes: size_of::<MeshStream>(),
            pPipelineStateSubobjectStream: std::ptr::from_ref(&stream).cast_mut().cast(),
        };
        // SAFETY: the stream is laid out as DirectX reads it and lives through the call.
        let state: ID3D12PipelineState = unsafe { self.device.CreatePipelineState(&described) }
            .map_err(|e| failed(&format!("the pipeline `{}`", desc.name), e))?;
        Ok(self.add_pipeline(state, true))
    }

    fn add_pipeline(&mut self, state: ID3D12PipelineState, mesh: bool) -> Pipeline {
        self.pipelines.push(Some(state));
        Pipeline { at: self.pipelines.len() as u32 - 1, mesh }
    }

    /// Puts the state of `new` behind the handle `kept`, as a shader reload does, and lets go
    /// of `new`. What still runs the old state finishes with it.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Profile, Shaders};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let shaders = Shaders::new("shaders")?;
    /// let kept = gpu.compute_pipeline("a", &shaders.compile("a.hlsl", "main", Profile::Compute)?)?;
    /// let new = gpu.compute_pipeline("a", &shaders.compile("a.hlsl", "main", Profile::Compute)?)?;
    /// gpu.replace_pipeline(kept, new)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn replace_pipeline(&mut self, kept: Pipeline, new: Pipeline) -> Result<()> {
        if kept.mesh != new.mesh {
            let message = "a pipeline that draws cannot take the place of one that computes";
            return Err(Error::new("gpu.bad_pipeline", message, "replace like with like"));
        }
        let gone = || Error::new("gpu.stale_handle", "the pipeline was let go of", "make it again");
        let state = self.pipelines.get_mut(new.at as usize).and_then(Option::take).ok_or_else(gone)?;
        let slot = self.pipelines.get_mut(kept.at as usize).ok_or_else(gone)?;
        let old = slot.replace(state);
        if let Some(old) = old {
            self.retire_pipeline(old);
        }
        Ok(())
    }

    pub(crate) fn pipeline(&self, handle: Pipeline, mesh: bool) -> Result<&ID3D12PipelineState> {
        if handle.mesh != mesh {
            let message = "a pipeline that computes was asked to draw, or the other way round";
            return Err(Error::new("gpu.bad_pipeline", message, "use the pipeline made for this"));
        }
        let state = self.pipelines.get(handle.at as usize).and_then(Option::as_ref);
        state.ok_or_else(|| Error::new("gpu.stale_handle", "the pipeline was let go of", "make it again"))
    }
}
