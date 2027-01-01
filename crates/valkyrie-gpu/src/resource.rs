//! Buffers, textures, ray tracing structures and the heaps some of them share. All are named by
//! handles with generations, and nothing is freed while the card may still read it.

use crate::desc::{BufferDesc, Category, State, TextureDesc};
use crate::device::{Gpu, failed};
use std::collections::{BTreeMap, BTreeSet};
use valkyrie_core::{Error, Result};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

const VIEWS: u32 = 65_536;
const TARGET_VIEWS: u32 = 512;
const DEPTH_VIEWS: u32 = 128;
/// The largest texture side DirectX allows.
const MOST_TEXELS: u32 = 16_384;

macro_rules! handle {
    ($(#[$docs:meta])* $name:ident) => {
        $(#[$docs])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
        pub struct $name {
            pub(crate) at: u32,
            pub(crate) generation: u32,
        }
    };
}

handle!(
    /// A buffer. Destroying it makes the handle, and every copy of it, an error to use.
    ///
    /// ```no_run
    /// use valkyrie_gpu::BufferDesc;
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let buffer = gpu.create_buffer(&BufferDesc::new("some", 64, 4))?;
    /// gpu.destroy_buffer(buffer)?;
    /// assert_eq!(gpu.destroy_buffer(buffer).unwrap_err().code(), "gpu.stale_handle");
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    Buffer
);
handle!(
    /// A two-dimensional texture.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let texture = gpu.create_texture(&TextureDesc::new("t", 8, 8, Format::Rgba8).storage())?;
    /// gpu.destroy_texture(texture)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    Texture
);
handle!(
    /// A ray tracing structure, of triangles or of instances of such. Each has a buffer of its
    /// own: packed into one, they built 20 to 60 times slower.
    ///
    /// ```no_run
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let scene = gpu.create_instances_accel("scene", 16)?;
    /// gpu.destroy_accel(scene)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    Accel
);
handle!(
    /// Memory that textures can be placed in, so that textures never alive at the same time
    /// share it.
    ///
    /// ```no_run
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let heap = gpu.create_heap(1 << 20)?;
    /// gpu.destroy_heap(heap)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    Heap
);

/// The triangles of a structure: positions as three 32-bit floats at the start of each vertex,
/// and three 32-bit indices a triangle.
///
/// ```no_run
/// use valkyrie_gpu::{BufferDesc, Triangles};
///
/// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// let points = gpu.create_buffer(&BufferDesc::new("points", 36, 12))?;
/// let indices = gpu.create_buffer(&BufferDesc::new("indices", 12, 4))?;
/// let triangle = Triangles { vertices: points, vertex_count: 3, stride: 12, indices, index_count: 3, first_index: 0 };
/// let shape = gpu.create_triangles_accel("triangle", &triangle)?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Triangles {
    /// The vertex buffer.
    pub vertices: Buffer,
    /// Vertices in it.
    pub vertex_count: u32,
    /// Bytes from one vertex to the next, at least 12.
    pub stride: u32,
    /// The index buffer.
    pub indices: Buffer,
    /// Indices of this structure: three a triangle.
    pub index_count: u32,
    /// Where its first index is, so that several structures can share one index buffer.
    pub first_index: u32,
}

/// One placed copy of a structure of triangles.
///
/// ```
/// use valkyrie_gpu::AccelInstance;
///
/// // The accel handle comes from `Gpu::create_triangles_accel`.
/// let rows = [[1.0, 0.0, 0.0, 5.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
/// assert_eq!(rows[0][3], 5.0);
/// let _: Option<AccelInstance> = None;
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AccelInstance {
    /// Which triangles.
    pub shape: Accel,
    /// Rotation and scale in the first three columns, the place in the last, row by row.
    pub transform: [[f32; 4]; 3],
    /// What a shader is told when a ray hits it, below 2 to the 24th.
    pub id: u32,
    /// A ray sees it when its own mask shares a bit with this.
    pub mask: u8,
    /// Whether parts of its triangles may be holes: a ray query that does not force everything
    /// opaque then meets each hit as a candidate, and its shader says whether it counts.
    pub holes: bool,
}

struct Slots<T> {
    items: Vec<(u32, Option<T>)>,
    free: Vec<u32>,
}

impl<T> Default for Slots<T> {
    fn default() -> Self {
        Slots { items: Vec::new(), free: Vec::new() }
    }
}

impl<T> Slots<T> {
    fn add(&mut self, item: T) -> (u32, u32) {
        if let Some(at) = self.free.pop() {
            let slot = &mut self.items[at as usize];
            slot.1 = Some(item);
            (at, slot.0)
        } else {
            self.items.push((1, Some(item)));
            (self.items.len() as u32 - 1, 1)
        }
    }

    fn get(&self, at: u32, generation: u32) -> Option<&T> {
        self.items.get(at as usize).filter(|s| s.0 == generation)?.1.as_ref()
    }

    fn get_mut(&mut self, at: u32, generation: u32) -> Option<&mut T> {
        self.items.get_mut(at as usize).filter(|s| s.0 == generation)?.1.as_mut()
    }

    fn remove(&mut self, at: u32, generation: u32) -> Option<T> {
        let slot = self.items.get_mut(at as usize).filter(|s| s.0 == generation)?;
        let item = slot.1.take()?;
        slot.0 += 1;
        self.free.push(at);
        Some(item)
    }

    fn live(&self) -> impl Iterator<Item = &T> {
        self.items.iter().filter_map(|s| s.1.as_ref())
    }
}

/// Places in one descriptor heap.
pub(crate) struct Views {
    pub(crate) heap: ID3D12DescriptorHeap,
    step: u32,
    next: u32,
    capacity: u32,
    free: Vec<u32>,
}

impl Views {
    fn new(device: &ID3D12Device5, kind: D3D12_DESCRIPTOR_HEAP_TYPE, capacity: u32, shaders: bool) -> Result<Views> {
        let flags = if shaders { D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE } else { D3D12_DESCRIPTOR_HEAP_FLAG_NONE };
        let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: capacity, Flags: flags, NodeMask: 0 };
        // SAFETY: the description lives through the call.
        let heap = unsafe { device.CreateDescriptorHeap(&desc) }.map_err(|e| failed("a descriptor heap", e))?;
        // SAFETY: a plain query.
        let step = unsafe { device.GetDescriptorHandleIncrementSize(kind) };
        Ok(Views { heap, step, next: 0, capacity, free: Vec::new() })
    }

    fn take(&mut self) -> Result<u32> {
        if let Some(at) = self.free.pop() {
            return Ok(at);
        }
        if self.next == self.capacity {
            let message = format!("more than {} views of one kind are alive", self.capacity);
            return Err(Error::new("gpu.too_many_views", message, "destroy what is no longer drawn"));
        }
        self.next += 1;
        Ok(self.next - 1)
    }

    pub(crate) fn cpu(&self, at: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        // SAFETY: the heap is alive; `at` is within it.
        let start = unsafe { self.heap.GetCPUDescriptorHandleForHeapStart() };
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start.ptr + (at * self.step) as usize }
    }
}

pub(crate) struct BufferSlot {
    pub(crate) resource: ID3D12Resource,
    pub(crate) desc: BufferDesc,
    pub(crate) state: State,
    read: u32,
    write: u32,
}

pub(crate) struct TextureSlot {
    pub(crate) resource: ID3D12Resource,
    pub(crate) desc: TextureDesc,
    pub(crate) state: State,
    /// Placed in a heap, whose memory is counted once for all in it.
    pub(crate) placed: bool,
    read: u32,
    write: Option<u32>,
    pub(crate) target: Option<u32>,
    bytes: u64,
}

pub(crate) struct AccelSlot {
    pub(crate) result: ID3D12Resource,
    pub(crate) scratch: ID3D12Resource,
    /// How many instances a structure of instances has room for.
    pub(crate) instances: Option<u32>,
    /// The shapes its last build placed.
    pub(crate) shapes: BTreeSet<Accel>,
    pub(crate) triangles: Option<Triangles>,
    pub(crate) view: Option<u32>,
    pub(crate) built: bool,
    bytes: u64,
}

struct HeapSlot {
    heap: ID3D12Heap,
    bytes: u64,
}

/// What a destroyed resource leaves to be let go of.
pub(crate) struct Retired {
    /// Kept only to be dropped late.
    _resources: Vec<ID3D12Resource>,
    _heap: Option<ID3D12Heap>,
    _pipeline: Option<ID3D12PipelineState>,
    views: Vec<u32>,
    target: Option<u32>,
    depth: Option<u32>,
}

pub(crate) struct Resources {
    buffers: Slots<BufferSlot>,
    textures: Slots<TextureSlot>,
    accels: Slots<AccelSlot>,
    heaps: Slots<HeapSlot>,
    pub(crate) views: Views,
    pub(crate) targets: Views,
    pub(crate) depths: Views,
    retired: Vec<(u64, Retired)>,
}

fn stale(what: &str) -> Error {
    let message = format!("the {what} of this handle was destroyed");
    Error::new("gpu.stale_handle", message, "keep the handle only as long as what it names")
}

impl Resources {
    pub(crate) fn new(device: &ID3D12Device5) -> Result<Resources> {
        Ok(Resources {
            buffers: Slots::default(),
            textures: Slots::default(),
            accels: Slots::default(),
            heaps: Slots::default(),
            views: Views::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, VIEWS, true)?,
            targets: Views::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_RTV, TARGET_VIEWS, false)?,
            depths: Views::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_DSV, DEPTH_VIEWS, false)?,
            retired: Vec::new(),
        })
    }

    pub(crate) fn buffer(&self, handle: Buffer) -> Result<&BufferSlot> {
        self.buffers.get(handle.at, handle.generation).ok_or_else(|| stale("buffer"))
    }

    pub(crate) fn buffer_mut(&mut self, handle: Buffer) -> Result<&mut BufferSlot> {
        self.buffers.get_mut(handle.at, handle.generation).ok_or_else(|| stale("buffer"))
    }

    pub(crate) fn texture(&self, handle: Texture) -> Result<&TextureSlot> {
        self.textures.get(handle.at, handle.generation).ok_or_else(|| stale("texture"))
    }

    pub(crate) fn texture_mut(&mut self, handle: Texture) -> Result<&mut TextureSlot> {
        self.textures.get_mut(handle.at, handle.generation).ok_or_else(|| stale("texture"))
    }

    pub(crate) fn accel(&self, handle: Accel) -> Result<&AccelSlot> {
        self.accels.get(handle.at, handle.generation).ok_or_else(|| stale("structure"))
    }

    pub(crate) fn accel_mut(&mut self, handle: Accel) -> Result<&mut AccelSlot> {
        self.accels.get_mut(handle.at, handle.generation).ok_or_else(|| stale("structure"))
    }

    /// Frees what was destroyed before the card reached `done`.
    pub(crate) fn collect(&mut self, done: u64) {
        let mut at = 0;
        while at < self.retired.len() {
            if self.retired[at].0 > done {
                at += 1;
                continue;
            }
            let (_, retired) = self.retired.swap_remove(at);
            self.views.free.extend(retired.views);
            self.targets.free.extend(retired.target);
            self.depths.free.extend(retired.depth);
        }
    }

    /// Ends the states a command list leaves behind: buffers fall back to the common state when
    /// it has run.
    pub(crate) fn end_list(&mut self) {
        for slot in &mut self.buffers.items {
            if let Some(buffer) = &mut slot.1 {
                buffer.state = State::Common;
            }
        }
    }

    pub(crate) fn memory(&self) -> Vec<(Category, u64)> {
        let mut total: BTreeMap<Category, u64> = BTreeMap::new();
        for buffer in self.buffers.live() {
            *total.entry(buffer.desc.category).or_default() += buffer.desc.bytes;
        }
        for texture in self.textures.live().filter(|t| !t.placed) {
            *total.entry(texture.desc.category).or_default() += texture.bytes;
        }
        for accel in self.accels.live() {
            *total.entry(Category::Accel).or_default() += accel.bytes;
        }
        for heap in self.heaps.live() {
            *total.entry(Category::Target).or_default() += heap.bytes;
        }
        total.into_iter().collect()
    }
}

/// A committed buffer in one of the standard heaps.
pub(crate) fn raw_buffer(
    device: &ID3D12Device5,
    bytes: u64,
    heap: D3D12_HEAP_TYPE,
    flags: D3D12_RESOURCE_FLAGS,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes.max(16).next_multiple_of(16),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let properties = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
    let mut resource: Option<ID3D12Resource> = None;
    // SAFETY: the descriptions live through the call and `resource` receives the result.
    unsafe { device.CreateCommittedResource(&properties, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut resource) }
        .map_err(|e| failed(&format!("a buffer of {bytes} bytes"), e))?;
    Ok(resource.expect("made above"))
}

pub(crate) fn format(format: crate::desc::Format) -> DXGI_FORMAT {
    use crate::desc::Format;
    match format {
        Format::Rgba8 => DXGI_FORMAT_R8G8B8A8_UNORM,
        Format::Rgba8Srgb => DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
        Format::Rgba16Float => DXGI_FORMAT_R16G16B16A16_FLOAT,
        Format::R32Float => DXGI_FORMAT_R32_FLOAT,
        Format::R32Uint => DXGI_FORMAT_R32_UINT,
        Format::Rg32Uint => DXGI_FORMAT_R32G32_UINT,
        Format::Rg16Float => DXGI_FORMAT_R16G16_FLOAT,
        Format::Depth32 => DXGI_FORMAT_D32_FLOAT,
    }
}

fn texture_desc(desc: &TextureDesc) -> Result<D3D12_RESOURCE_DESC> {
    let sized = |n: u32| (1..=MOST_TEXELS).contains(&n);
    if !sized(desc.width) || !sized(desc.height) {
        let message = format!("`{}` is {} by {} texels", desc.name, desc.width, desc.height);
        let fix = "use sides of 1 to 16384";
        return Err(Error::new("gpu.bad_texture", message, fix));
    }
    if desc.format.is_depth() && desc.storage {
        let message = format!("`{}` is a depth buffer that shaders write", desc.name);
        return Err(Error::new("gpu.bad_texture", message, "use R32Float for depth a shader makes"));
    }
    let mut flags = D3D12_RESOURCE_FLAG_NONE;
    if desc.target {
        flags |= if desc.format.is_depth() {
            D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL
        } else {
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
        };
    }
    if desc.storage {
        flags |= D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    }
    let most = desc.width.max(desc.height).ilog2() + 1;
    let only_read = !desc.target && !desc.storage;
    if desc.mips == 0 || desc.mips > most || (desc.mips > 1 && !only_read) {
        let message = format!("`{}` has {} sizes", desc.name, desc.mips);
        let fix = "a texture that is only read may have up to one size for each halving, down to one texel";
        return Err(Error::new("gpu.bad_texture", message, fix));
    }
    if desc.format == crate::desc::Format::Rgba8Srgb && !only_read {
        let message = format!("`{}` is an sRGB texture that is written", desc.name);
        return Err(Error::new("gpu.bad_texture", message, "use Rgba8 and encode in the shader"));
    }
    // A depth buffer is made without a type, so that it can also be read as a float.
    let stored = if desc.format.is_depth() { DXGI_FORMAT_R32_TYPELESS } else { format(desc.format) };
    Ok(D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(desc.width),
        Height: desc.height,
        DepthOrArraySize: 1,
        MipLevels: desc.mips as u16,
        Format: stored,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    })
}

impl Gpu {
    /// Makes a buffer on the card. It starts with undefined contents.
    ///
    /// ```no_run
    /// use valkyrie_gpu::BufferDesc;
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let buffer = gpu.create_buffer(&BufferDesc::new("numbers", 256, 4))?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn create_buffer(&mut self, desc: &BufferDesc) -> Result<Buffer> {
        if desc.bytes == 0 || !desc.stride.is_multiple_of(4) || desc.stride > 2048 {
            let message = format!("`{}` has {} bytes with a stride of {}", desc.name, desc.bytes, desc.stride);
            let fix = "use at least 1 byte and a stride of 0 or a multiple of 4 up to 2048";
            return Err(Error::new("gpu.bad_buffer", message, fix));
        }
        let resource = raw_buffer(
            &self.device,
            desc.bytes,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_COMMON,
        )?;
        name(&resource, &desc.name);
        let (read, write) = (self.resources.views.take()?, self.resources.views.take()?);
        let stride = desc.stride;
        let (format, elements, raw) = if stride == 0 {
            (DXGI_FORMAT_R32_TYPELESS, desc.bytes.max(16).next_multiple_of(16) / 4, true)
        } else {
            (DXGI_FORMAT_UNKNOWN, desc.bytes / u64::from(stride), false)
        };
        let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV {
                    FirstElement: 0,
                    NumElements: elements as u32,
                    StructureByteStride: stride,
                    Flags: if raw { D3D12_BUFFER_SRV_FLAG_RAW } else { D3D12_BUFFER_SRV_FLAG_NONE },
                },
            },
        };
        let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_UAV {
                    NumElements: elements as u32,
                    StructureByteStride: stride,
                    Flags: if raw { D3D12_BUFFER_UAV_FLAG_RAW } else { D3D12_BUFFER_UAV_FLAG_NONE },
                    ..Default::default()
                },
            },
        };
        // SAFETY: the views describe the buffer just made, within its size.
        unsafe {
            self.device.CreateShaderResourceView(&resource, Some(&srv), self.resources.views.cpu(read));
            self.device.CreateUnorderedAccessView(&resource, None, Some(&uav), self.resources.views.cpu(write));
        }
        let slot = BufferSlot { resource, desc: desc.clone(), state: State::Common, read, write };
        let (at, generation) = self.resources.buffers.add(slot);
        Ok(Buffer { at, generation })
    }

    /// Makes a texture on the card.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let depth = gpu.create_texture(&TextureDesc::new("depth", 64, 64, Format::Depth32).target())?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn create_texture(&mut self, desc: &TextureDesc) -> Result<Texture> {
        let described = texture_desc(desc)?;
        let properties = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: the descriptions live through the call and `resource` receives the result.
        unsafe {
            self.device.CreateCommittedResource(
                &properties,
                D3D12_HEAP_FLAG_NONE,
                &described,
                D3D12_RESOURCE_STATE_COMMON,
                optimised_clear(desc).as_ref().map(std::ptr::from_ref),
                &mut resource,
            )
        }
        .map_err(|e| failed(&format!("the texture `{}`", desc.name), e))?;
        self.add_texture(desc, resource.expect("made above"), false)
    }

    /// Bytes a placed texture takes in a heap, and what its place must be a multiple of.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// let gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let (bytes, align) = gpu.texture_memory(&TextureDesc::new("t", 256, 256, Format::Rgba8).target())?;
    /// assert!(bytes >= 256 * 256 * 4 && align.is_power_of_two());
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn texture_memory(&self, desc: &TextureDesc) -> Result<(u64, u64)> {
        let described = texture_desc(desc)?;
        // SAFETY: a plain query about the description.
        let info = unsafe { self.device.GetResourceAllocationInfo(0, &[described]) };
        Ok((info.SizeInBytes, info.Alignment))
    }

    /// Makes memory for textures that are drawn into or written, to share.
    ///
    /// ```no_run
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let heap = gpu.create_heap(4 << 20)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn create_heap(&mut self, bytes: u64) -> Result<Heap> {
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: bytes.max(1).next_multiple_of(65_536),
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Alignment: 65_536,
            Flags: D3D12_HEAP_FLAG_ALLOW_ALL_BUFFERS_AND_TEXTURES,
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: `heap` receives the new heap.
        unsafe { self.device.CreateHeap(&desc, &mut heap) }.map_err(|e| failed("a heap", e))?;
        let (at, generation) =
            self.resources.heaps.add(HeapSlot { heap: heap.expect("made above"), bytes: desc.SizeInBytes });
        Ok(Heap { at, generation })
    }

    /// Makes a texture at `offset` in a heap. Before each use after another texture of the same
    /// place was used, activate it with [`Gpu::activate`], and write all of it before reading.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let desc = TextureDesc::new("t", 64, 64, Format::Rgba8).storage();
    /// let heap = gpu.create_heap(gpu.texture_memory(&desc)?.0)?;
    /// let texture = gpu.create_texture_in(heap, 0, &desc)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn create_texture_in(&mut self, heap: Heap, offset: u64, desc: &TextureDesc) -> Result<Texture> {
        let described = texture_desc(desc)?;
        let (bytes, align) = self.texture_memory(desc)?;
        let slot = self.resources.heaps.get(heap.at, heap.generation).ok_or_else(|| stale("heap"))?;
        if !offset.is_multiple_of(align) || offset + bytes > slot.bytes {
            let message = format!("`{}` does not fit its heap at {offset}", desc.name);
            return Err(Error::new("gpu.bad_texture", message, "use `texture_memory` for its size and place"));
        }
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: the place was checked to lie within the heap.
        unsafe {
            self.device.CreatePlacedResource(
                &slot.heap,
                offset,
                &described,
                D3D12_RESOURCE_STATE_COMMON,
                optimised_clear(desc).as_ref().map(std::ptr::from_ref),
                &mut resource,
            )
        }
        .map_err(|e| failed(&format!("the placed texture `{}`", desc.name), e))?;
        self.add_texture(desc, resource.expect("made above"), true)
    }

    pub(crate) fn add_texture(
        &mut self,
        desc: &TextureDesc,
        resource: ID3D12Resource,
        placed: bool,
    ) -> Result<Texture> {
        name(&resource, &desc.name);
        let bytes = self.texture_memory(desc)?.0;
        let read = self.resources.views.take()?;
        let shown = if desc.format.is_depth() { DXGI_FORMAT_R32_FLOAT } else { format(desc.format) };
        let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: shown,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV { MipLevels: desc.mips, ..Default::default() },
            },
        };
        // SAFETY: each view fits the texture's format and use.
        unsafe { self.device.CreateShaderResourceView(&resource, Some(&srv), self.resources.views.cpu(read)) };
        let write = if desc.storage {
            let at = self.resources.views.take()?;
            // SAFETY: as above.
            unsafe { self.device.CreateUnorderedAccessView(&resource, None, None, self.resources.views.cpu(at)) };
            Some(at)
        } else {
            None
        };
        let target = if !desc.target {
            None
        } else if desc.format.is_depth() {
            let at = self.resources.depths.take()?;
            let view = D3D12_DEPTH_STENCIL_VIEW_DESC {
                Format: DXGI_FORMAT_D32_FLOAT,
                ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            // SAFETY: as above.
            unsafe { self.device.CreateDepthStencilView(&resource, Some(&view), self.resources.depths.cpu(at)) };
            Some(at)
        } else {
            let at = self.resources.targets.take()?;
            // SAFETY: as above.
            unsafe { self.device.CreateRenderTargetView(&resource, None, self.resources.targets.cpu(at)) };
            Some(at)
        };
        let slot =
            TextureSlot { resource, desc: desc.clone(), state: State::Common, placed, read, write, target, bytes };
        let (at, generation) = self.resources.textures.add(slot);
        Ok(Texture { at, generation })
    }

    fn retire(&mut self, retired: Retired) {
        // The frame being recorded may still name it.
        let value = self.submitted + u64::from(self.recording.is_some());
        self.resources.retired.push((value, retired));
    }

    /// Destroys a buffer. Its memory is freed once the card has done all that may use it.
    ///
    /// ```no_run
    /// use valkyrie_gpu::BufferDesc;
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let buffer = gpu.create_buffer(&BufferDesc::new("b", 4, 4))?;
    /// gpu.destroy_buffer(buffer)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn destroy_buffer(&mut self, handle: Buffer) -> Result<()> {
        let slot = self.resources.buffers.remove(handle.at, handle.generation).ok_or_else(|| stale("buffer"))?;
        let views = vec![slot.read, slot.write];
        self.retire(Retired {
            _resources: vec![slot.resource],
            _heap: None,
            _pipeline: None,
            views,
            target: None,
            depth: None,
        });
        Ok(())
    }

    /// Destroys a texture.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let texture = gpu.create_texture(&TextureDesc::new("t", 4, 4, Format::Rgba8))?;
    /// gpu.destroy_texture(texture)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn destroy_texture(&mut self, handle: Texture) -> Result<()> {
        let slot = self.resources.textures.remove(handle.at, handle.generation).ok_or_else(|| stale("texture"))?;
        let mut views = vec![slot.read];
        views.extend(slot.write);
        let (target, depth) = if slot.desc.format.is_depth() { (None, slot.target) } else { (slot.target, None) };
        self.retire(Retired { _resources: vec![slot.resource], _heap: None, _pipeline: None, views, target, depth });
        Ok(())
    }

    /// Destroys a heap. Destroy the textures in it first.
    ///
    /// ```no_run
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let heap = gpu.create_heap(65_536)?;
    /// gpu.destroy_heap(heap)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn destroy_heap(&mut self, handle: Heap) -> Result<()> {
        let slot = self.resources.heaps.remove(handle.at, handle.generation).ok_or_else(|| stale("heap"))?;
        let retired = Retired {
            _resources: Vec::new(),
            _heap: Some(slot.heap),
            _pipeline: None,
            views: Vec::new(),
            target: None,
            depth: None,
        };
        self.retire(retired);
        Ok(())
    }

    pub(crate) fn retire_pipeline(&mut self, state: ID3D12PipelineState) {
        self.retire(Retired {
            _resources: Vec::new(),
            _heap: None,
            _pipeline: Some(state),
            views: Vec::new(),
            target: None,
            depth: None,
        });
    }

    /// The number by which shaders read a buffer or texture, in `ResourceDescriptorHeap`.
    ///
    /// ```no_run
    /// use valkyrie_gpu::BufferDesc;
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let buffer = gpu.create_buffer(&BufferDesc::new("b", 4, 4))?;
    /// let number = gpu.read_index(buffer)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn read_index(&self, of: impl Into<Res>) -> Result<u32> {
        match of.into() {
            Res::Buffer(b) => Ok(self.resources.buffer(b)?.read),
            Res::Texture(t) => Ok(self.resources.texture(t)?.read),
            Res::Accel(a) => {
                let slot = self.resources.accel(a)?;
                let unreadable = |why: &str| Error::new("gpu.not_readable", why.to_string(), "read a built scene");
                let view = slot.view.ok_or_else(|| unreadable("this structure is of triangles"))?;
                if !slot.built {
                    return Err(unreadable("the scene is not built, or a shape of it was destroyed"));
                }
                Ok(view)
            }
        }
    }

    /// The number by which shaders write a buffer or storage texture.
    ///
    /// ```no_run
    /// use valkyrie_gpu::BufferDesc;
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let buffer = gpu.create_buffer(&BufferDesc::new("b", 4, 4))?;
    /// let number = gpu.storage_index(buffer)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn storage_index(&self, of: impl Into<Res>) -> Result<u32> {
        let cannot = || {
            let fix = "make the texture with `TextureDesc::storage`";
            Error::new("gpu.not_writable", "shaders cannot write this", fix)
        };
        match of.into() {
            Res::Buffer(b) => Ok(self.resources.buffer(b)?.write),
            Res::Texture(t) => self.resources.texture(t)?.write.ok_or_else(cannot),
            Res::Accel(_) => Err(cannot()),
        }
    }

    /// Makes room for the triangles' structure; build it in a pass with
    /// [`crate::Commands::build_triangles`].
    ///
    /// ```no_run
    /// use valkyrie_gpu::{BufferDesc, Triangles};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let vertices = gpu.create_buffer(&BufferDesc::new("v", 36, 12))?;
    /// let indices = gpu.create_buffer(&BufferDesc::new("i", 12, 4))?;
    /// let shape = Triangles { vertices, vertex_count: 3, stride: 12, indices, index_count: 3, first_index: 0 };
    /// let accel = gpu.create_triangles_accel("triangle", &shape)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn create_triangles_accel(&mut self, label: &str, triangles: &Triangles) -> Result<Accel> {
        if triangles.stride < 12 || triangles.index_count == 0 || !triangles.index_count.is_multiple_of(3) {
            let message = format!("`{label}` has {} indices, stride {}", triangles.index_count, triangles.stride);
            let fix = "give three indices a triangle and vertices of at least 12 bytes";
            return Err(Error::new("gpu.bad_triangles", message, fix));
        }
        let geometry = self.geometry(triangles)?;
        let inputs = crate::commands::triangle_inputs(&geometry);
        self.make_accel(label, &inputs, Some(*triangles), 0)
    }

    /// Makes room for a structure of up to `instances` placed shapes; build it in a pass with
    /// [`crate::Commands::build_instances`].
    ///
    /// ```no_run
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let scene = gpu.create_instances_accel("scene", 1000)?;
    /// let number = gpu.read_index(scene)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn create_instances_accel(&mut self, label: &str, instances: u32) -> Result<Accel> {
        let inputs = crate::commands::instance_inputs(0, instances.max(1));
        self.make_accel(label, &inputs, None, instances.max(1))
    }

    pub(crate) fn geometry(&self, triangles: &Triangles) -> Result<D3D12_RAYTRACING_GEOMETRY_DESC> {
        let vertices = self.resources.buffer(triangles.vertices)?;
        let indices = self.resources.buffer(triangles.indices)?;
        let wanted = u64::from(triangles.vertex_count) * u64::from(triangles.stride);
        if wanted > vertices.desc.bytes.next_multiple_of(16)
            || u64::from(triangles.first_index + triangles.index_count) * 4 > indices.desc.bytes
        {
            let message = "the triangles reach past the end of their buffers";
            return Err(Error::new("gpu.bad_triangles", message, "check the counts and the stride"));
        }
        // SAFETY: plain queries of live buffers.
        let (vertex_start, index_start) =
            unsafe { (vertices.resource.GetGPUVirtualAddress(), indices.resource.GetGPUVirtualAddress()) };
        Ok(D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    Transform3x4: 0,
                    IndexFormat: DXGI_FORMAT_R32_UINT,
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    IndexCount: triangles.index_count,
                    VertexCount: triangles.vertex_count,
                    IndexBuffer: index_start + u64::from(triangles.first_index) * 4,
                    VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                        StartAddress: vertex_start,
                        StrideInBytes: u64::from(triangles.stride),
                    },
                },
            },
        })
    }

    fn make_accel(
        &mut self,
        label: &str,
        inputs: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS,
        triangles: Option<Triangles>,
        instances: u32,
    ) -> Result<Accel> {
        let mut sizes = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        // SAFETY: fills the sizes for the inputs, whose geometry lives through the call.
        unsafe { self.device.GetRaytracingAccelerationStructurePrebuildInfo(inputs, &mut sizes) };
        let unordered = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        let result = raw_buffer(
            &self.device,
            sizes.ResultDataMaxSizeInBytes,
            D3D12_HEAP_TYPE_DEFAULT,
            unordered,
            D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
        )?;
        name(&result, label);
        let scratch = raw_buffer(
            &self.device,
            sizes.ScratchDataSizeInBytes,
            D3D12_HEAP_TYPE_DEFAULT,
            unordered,
            D3D12_RESOURCE_STATE_COMMON,
        )?;
        let bytes = sizes.ResultDataMaxSizeInBytes + sizes.ScratchDataSizeInBytes;
        let room = (instances > 0).then_some(instances);
        let view = if instances > 0 {
            let at = self.resources.views.take()?;
            let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_UNKNOWN,
                ViewDimension: D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV {
                        // SAFETY: a plain query.
                        Location: unsafe { result.GetGPUVirtualAddress() },
                    },
                },
            };
            // SAFETY: a structure's view names no resource, only its address.
            unsafe {
                self.device.CreateShaderResourceView(None::<&ID3D12Resource>, Some(&srv), self.resources.views.cpu(at));
            }
            Some(at)
        } else {
            None
        };
        let slot = AccelSlot {
            result,
            scratch,
            instances: room,
            shapes: BTreeSet::new(),
            triangles,
            view,
            built: false,
            bytes,
        };
        let (at, generation) = self.resources.accels.add(slot);
        Ok(Accel { at, generation })
    }

    /// Destroys a ray tracing structure.
    ///
    /// ```no_run
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let scene = gpu.create_instances_accel("scene", 1)?;
    /// gpu.destroy_accel(scene)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn destroy_accel(&mut self, handle: Accel) -> Result<()> {
        let slot = self.resources.accels.remove(handle.at, handle.generation).ok_or_else(|| stale("structure"))?;
        let resources = vec![slot.result, slot.scratch];
        // A scene that placed it still holds its address: not to be traced until built again.
        for scene in self.resources.accels.items.iter_mut().filter_map(|i| i.1.as_mut()) {
            if scene.shapes.contains(&handle) {
                scene.built = false;
            }
        }
        let views = slot.view.into_iter().collect();
        self.retire(Retired { _resources: resources, _heap: None, _pipeline: None, views, target: None, depth: None });
        Ok(())
    }
}

/// What a state, a barrier or a view can be about.
///
/// ```no_run
/// use valkyrie_gpu::{BufferDesc, State};
///
/// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// let buffer = gpu.create_buffer(&BufferDesc::new("b", 4, 4))?;
/// gpu.begin_frame()?;
/// gpu.transition(buffer, State::Storage)?; // `Buffer`, `Texture` and `Accel` all turn into it
/// gpu.end_frame()?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Res {
    /// A buffer.
    Buffer(Buffer),
    /// A texture.
    Texture(Texture),
    /// A ray tracing structure.
    Accel(Accel),
}

impl From<Buffer> for Res {
    fn from(b: Buffer) -> Res {
        Res::Buffer(b)
    }
}

impl From<Texture> for Res {
    fn from(t: Texture) -> Res {
        Res::Texture(t)
    }
}

impl From<Accel> for Res {
    fn from(a: Accel) -> Res {
        Res::Accel(a)
    }
}

/// The colour or depth a target is most often cleared to, told to the card at its making.
fn optimised_clear(desc: &TextureDesc) -> Option<D3D12_CLEAR_VALUE> {
    if !desc.target {
        return None;
    }
    // Depth is reversed: 0 is the far end.
    let anonymous = if desc.format.is_depth() {
        D3D12_CLEAR_VALUE_0 { DepthStencil: D3D12_DEPTH_STENCIL_VALUE { Depth: 0.0, Stencil: 0 } }
    } else {
        D3D12_CLEAR_VALUE_0 { Color: [0.0; 4] }
    };
    Some(D3D12_CLEAR_VALUE { Format: format(desc.format), Anonymous: anonymous })
}

/// Names a resource for PIX and the debug layer.
pub(crate) fn name(resource: &ID3D12Resource, label: &str) {
    let wide: Vec<u16> = label.encode_utf16().chain([0]).collect();
    // SAFETY: a text ending in zero that lives through the call. A refused name is no loss.
    let _ = unsafe { resource.SetName(windows::core::PCWSTR(wide.as_ptr())) };
}
