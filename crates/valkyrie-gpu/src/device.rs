//! Opening the card: which one, whether it can do what the engine needs, the queue, the frames
//! in flight and what the debug layer says.

use crate::desc::Category;
use crate::frame::{FrameSlot, MOST_PASSES};
use crate::pipeline::root_signature;
use crate::resource::Resources;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use valkyrie_core::{Error, Result};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_1;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::core::{Interface, PCWSTR};

/// Whether this program has turned the debug layer on.
static LAYER_ON: AtomicBool = AtomicBool::new(false);
/// Cards open that were opened without it.
static UNCHECKED: AtomicUsize = AtomicUsize::new(0);

/// The least graphics memory a card needs: the engine is to stay under this much.
const LEAST_MEMORY: usize = 6_000_000_000;

/// Frames the processor may be ahead of the card.
pub(crate) const FRAMES: usize = 2;

/// How to open the card.
///
/// ```
/// use valkyrie_gpu::Settings;
///
/// assert_eq!(Settings::default().upload_bytes, 32 << 20);
/// ```
#[derive(Clone, Debug)]
pub struct Settings {
    /// Turn on DirectX's debug layer: every mistake becomes a message, see `Gpu::messages`.
    /// On by default in development builds. Needs the Windows "Graphics Tools" feature.
    pub debug: bool,
    /// Also check what shaders do with memory. Very slow; for finding one fault.
    pub gpu_validation: bool,
    /// Use Microsoft's software renderer instead of a card, for machines without one.
    pub software: bool,
    /// Bytes each frame may upload through `Gpu::write_buffer`.
    pub upload_bytes: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { debug: cfg!(debug_assertions), gpu_validation: false, software: false, upload_bytes: 32 << 20 }
    }
}

/// The card that was opened.
///
/// ```no_run
/// let gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// assert!(!gpu.adapter().name.is_empty());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Debug)]
pub struct Adapter {
    /// What it calls itself.
    pub name: String,
    /// Memory on the card, in bytes.
    pub memory_bytes: u64,
    /// The driver's version, as four numbers.
    pub driver: [u16; 4],
}

/// Video memory in bytes: what the engine made, by what it is for, and what Windows says.
///
/// ```no_run
/// let gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// let memory = gpu.memory();
/// assert!(memory.used_by_process <= memory.budget || memory.budget == 0);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct MemoryUse {
    /// Bytes of the live buffers, textures and structures, for each category that has any.
    pub by_category: Vec<(Category, u64)>,
    /// What Windows says this program may use of the card's memory now.
    pub budget: u64,
    /// What Windows says this program uses of it, DirectX's own included.
    pub used_by_process: u64,
}

/// An open graphics card. Everything made with it lives no longer than it does.
///
/// ```no_run
/// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// gpu.begin_frame()?;
/// gpu.end_frame()?;
/// gpu.wait_idle()?;
/// assert!(gpu.messages().is_empty());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Gpu {
    pub(crate) device: ID3D12Device5,
    pub(crate) factory: IDXGIFactory6,
    pub(crate) queue: ID3D12CommandQueue,
    pub(crate) list: ID3D12GraphicsCommandList6,
    fence: ID3D12Fence,
    event: HANDLE,
    /// The value the last submitted work signals.
    pub(crate) submitted: u64,
    pub(crate) resources: Resources,
    pub(crate) root: ID3D12RootSignature,
    pub(crate) pipelines: Vec<Option<ID3D12PipelineState>>,
    pub(crate) slots: Vec<FrameSlot>,
    /// The frame being recorded.
    pub(crate) recording: Option<usize>,
    pub(crate) next_slot: usize,
    pub(crate) queries: ID3D12QueryHeap,
    pub(crate) ticks_per_second: u64,
    pub(crate) last_times: Vec<crate::frame::PassTime>,
    pub(crate) readbacks: Vec<Option<crate::frame::Readback>>,
    /// Numbers given out, so that an old ticket is never taken for a new one.
    pub(crate) tickets: u64,
    pub(crate) journal: crate::frame::Journal,
    /// Opened without the debug layer, which may then no longer be turned on.
    unchecked: bool,
    adapter: IDXGIAdapter3,
    about: Adapter,
    info: Option<ID3D12InfoQueue>,
    said: Vec<String>,
}

pub(crate) fn failed(what: &str, error: windows::core::Error) -> Error {
    let message = format!("{what}: {}", error.message());
    Error::new("gpu.failed", message, "see the debug layer's messages; update the graphics driver")
}

fn unsupported(name: &str, missing: &[&str]) -> Error {
    let message = format!("{name} cannot do: {}", missing.join(", "));
    Error::new("gpu.unsupported_card", message, "use a card with DirectX 12 Ultimate and a current driver")
}

/// Names of what the engine needs and this device does not have.
fn missing(device: &ID3D12Device5) -> Vec<&'static str> {
    fn ask<T: Default>(device: &ID3D12Device5, feature: D3D12_FEATURE, data: &mut T) -> bool {
        // SAFETY: `data` is the structure that `feature` asks for, and its size is given.
        unsafe { device.CheckFeatureSupport(feature, std::ptr::from_mut(data).cast::<c_void>(), size_of::<T>() as u32) }
            .is_ok()
    }
    let mut missing = Vec::new();
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    let binding = ask(device, D3D12_FEATURE_D3D12_OPTIONS, &mut options);
    if !binding || options.ResourceBindingTier.0 < D3D12_RESOURCE_BINDING_TIER_3.0 {
        missing.push("resource binding tier 3");
    }
    // Textures that are drawn into share heaps with those that are not.
    if !binding || options.ResourceHeapTier.0 < D3D12_RESOURCE_HEAP_TIER_2.0 {
        missing.push("resource heap tier 2");
    }
    let mut rays = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    if !ask(device, D3D12_FEATURE_D3D12_OPTIONS5, &mut rays) || rays.RaytracingTier.0 < D3D12_RAYTRACING_TIER_1_1.0 {
        missing.push("ray tracing tier 1.1");
    }
    let mut meshes = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
    if !ask(device, D3D12_FEATURE_D3D12_OPTIONS7, &mut meshes) || meshes.MeshShaderTier.0 < D3D12_MESH_SHADER_TIER_1.0 {
        missing.push("mesh shaders");
    }
    let mut model = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL_6_6 };
    if !ask(device, D3D12_FEATURE_SHADER_MODEL, &mut model) || model.HighestShaderModel.0 < D3D_SHADER_MODEL_6_6.0 {
        missing.push("Shader Model 6.6");
    }
    missing
}

impl Gpu {
    /// Opens the fastest card, or the software renderer. Fails with `gpu.unsupported_card`,
    /// naming what is missing, when it cannot do what the engine needs.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Gpu, Settings};
    ///
    /// let gpu = Gpu::open(&Settings { debug: true, ..Settings::default() })?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn open(settings: &Settings) -> Result<Gpu> {
        let mut debug = settings.debug;
        // Turning it on once a device exists would remove that device.
        if debug && !LAYER_ON.load(Ordering::SeqCst) && UNCHECKED.load(Ordering::SeqCst) > 0 {
            let fix = "open the first card with the debug layer, or close it first";
            let message = "the debug layer cannot be turned on while a card is in use without it";
            return Err(Error::new("gpu.debug_too_late", message, fix));
        }
        if debug {
            let mut layer: Option<ID3D12Debug1> = None;
            // SAFETY: asks DirectX for its debug interface and turns it on, before any device.
            unsafe {
                if D3D12GetDebugInterface(&mut layer).is_ok()
                    && let Some(layer) = layer
                {
                    layer.EnableDebugLayer();
                    layer.SetEnableGPUBasedValidation(settings.gpu_validation);
                    LAYER_ON.store(true, Ordering::SeqCst);
                } else {
                    debug = false;
                }
            }
            if !debug {
                let fix = "add the Windows optional feature \"Graphics Tools\", or turn debug off";
                return Err(Error::new("gpu.no_debug_layer", "the debug layer is not installed", fix));
            }
        }
        // SAFETY: plain calls with no borrowed data.
        let factory: IDXGIFactory6 = unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) }
            .map_err(|e| failed("making the DXGI factory", e))?;
        // SAFETY: as above.
        let adapter: IDXGIAdapter3 = unsafe {
            if settings.software {
                factory.EnumWarpAdapter()
            } else {
                factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE)
            }
        }
        .map_err(|e| failed("finding a graphics card", e))?;
        // SAFETY: fills and returns the description.
        let described = unsafe { adapter.GetDesc1() }.map_err(|e| failed("reading the card's description", e))?;
        let name = String::from_utf16_lossy(&described.Description).trim_end_matches('\0').to_string();
        // SAFETY: the interface asked about is only queried for the driver's version.
        let version = unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }.unwrap_or(0) as u64;
        let driver = [48, 32, 16, 0].map(|shift| (version >> shift) as u16);
        let about = Adapter { name: name.clone(), memory_bytes: described.DedicatedVideoMemory as u64, driver };

        let mut device: Option<ID3D12Device5> = None;
        // SAFETY: `device` receives the new device.
        unsafe { D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_1, &mut device) }
            .map_err(|_| unsupported(&name, &["DirectX 12 feature level 12.1"]))?;
        let device = device.ok_or_else(|| unsupported(&name, &["DirectX 12"]))?;
        let mut lacking = missing(&device);
        if !settings.software && described.DedicatedVideoMemory < LEAST_MEMORY {
            lacking.push("6 GB of graphics memory");
        }
        if !lacking.is_empty() {
            return Err(unsupported(&name, &lacking));
        }
        let info = debug.then(|| device.cast::<ID3D12InfoQueue>().ok()).flatten();

        // SAFETY: the descriptions live through the calls; the objects are owned by `Gpu`.
        unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                    ..Default::default()
                })
                .map_err(|e| failed("making the queue", e))?;
            let mut slots = Vec::with_capacity(FRAMES);
            for _ in 0..FRAMES {
                slots.push(FrameSlot::new(&device, settings.upload_bytes)?);
            }
            let list: ID3D12GraphicsCommandList6 = device
                .CreateCommandList1(0, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_FLAG_NONE)
                .map_err(|e| failed("making the command list", e))?;
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(|e| failed("a fence", e))?;
            let event = CreateEventW(None, false, false, PCWSTR::null()).map_err(|e| failed("an event", e))?;
            let mut queries: Option<ID3D12QueryHeap> = None;
            let count = (2 * MOST_PASSES * FRAMES) as u32;
            let heap = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: count, NodeMask: 0 };
            device.CreateQueryHeap(&heap, &mut queries).map_err(|e| failed("the timestamp queries", e))?;
            let ticks_per_second = queue.GetTimestampFrequency().map_err(|e| failed("the clock of the queue", e))?;
            let root = root_signature(&device)?;
            let resources = Resources::new(&device)?;
            let unchecked = !LAYER_ON.load(Ordering::SeqCst);
            if unchecked {
                UNCHECKED.fetch_add(1, Ordering::SeqCst);
            }
            Ok(Gpu {
                device,
                factory,
                queue,
                list,
                fence,
                event,
                submitted: 0,
                resources,
                root,
                pipelines: Vec::new(),
                slots,
                recording: None,
                next_slot: 0,
                queries: queries.expect("made above"),
                ticks_per_second,
                last_times: Vec::new(),
                readbacks: Vec::new(),
                tickets: 0,
                journal: Default::default(),
                unchecked,
                adapter,
                about,
                info,
                said: Vec::new(),
            })
        }
    }

    /// The card.
    ///
    /// ```no_run
    /// let gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// println!("{}", gpu.adapter().name);
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn adapter(&self) -> &Adapter {
        &self.about
    }

    /// What the debug layer has said since the last call: errors and warnings. Empty without
    /// the debug layer. In a test, anything here is a failure.
    ///
    /// ```no_run
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// assert!(gpu.messages().is_empty());
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn messages(&mut self) -> Vec<String> {
        self.collect_messages();
        std::mem::take(&mut self.said)
    }

    fn collect_messages(&mut self) {
        let Some(info) = &self.info else { return };
        // SAFETY: each message is read into a buffer of the length the queue asked for, aligned
        // for the structure at its start, and its text is read within the length it gives.
        unsafe {
            for at in 0..info.GetNumStoredMessages() {
                let mut length = 0;
                let _ = info.GetMessage(at, None, &mut length);
                let mut space = vec![0u64; length.div_ceil(8)];
                let message = space.as_mut_ptr().cast::<D3D12_MESSAGE>();
                if length == 0 || info.GetMessage(at, Some(message), &mut length).is_err() {
                    continue;
                }
                let message = &*message;
                if message.Severity.0 <= D3D12_MESSAGE_SEVERITY_WARNING.0 {
                    let text = std::slice::from_raw_parts(message.pDescription, message.DescriptionByteLength);
                    let text = String::from_utf8_lossy(text);
                    self.said.push(text.trim_end_matches('\0').to_string());
                }
            }
            info.ClearStoredMessages();
        }
    }

    /// Video memory by category, and what Windows says of the whole program.
    ///
    /// ```no_run
    /// let gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// assert!(gpu.memory().budget > 0);
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn memory(&self) -> MemoryUse {
        let mut out = MemoryUse { by_category: self.resources.memory(), ..MemoryUse::default() };
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: fills the structure.
        if unsafe { self.adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }.is_ok() {
            (out.budget, out.used_by_process) = (info.Budget, info.CurrentUsage);
        }
        out
    }

    /// The value the card has reached.
    pub(crate) fn completed(&self) -> u64 {
        // SAFETY: reads the fence.
        unsafe { self.fence.GetCompletedValue() }
    }

    /// Submits the closed command list and returns the value that says it is done.
    pub(crate) fn submit(&mut self) -> Result<u64> {
        let list: ID3D12CommandList = self.list.cast().map_err(|e| failed("the command list", e))?;
        // SAFETY: the list is closed, and what it names is kept until the fence says so.
        unsafe { self.queue.ExecuteCommandLists(&[Some(list)]) };
        self.signal()
    }

    /// Marks the end of what is in the queue now, and gives the number to wait for.
    pub(crate) fn signal(&mut self) -> Result<u64> {
        self.submitted += 1;
        // SAFETY: the queue and the fence are alive.
        unsafe {
            self.queue.Signal(&self.fence, self.submitted).map_err(|e| self.lost(e))?;
            self.device.GetDeviceRemovedReason().map_err(|e| self.lost(e))?;
        }
        Ok(self.submitted)
    }

    /// The card stopped. Says what it was doing.
    pub(crate) fn lost(&self, error: windows::core::Error) -> Error {
        let passes: Vec<&str> = self.slots.iter().flat_map(|s| s.names.iter().map(String::as_str)).collect();
        // SAFETY: reads why the device was removed.
        let why = unsafe { self.device.GetDeviceRemovedReason() }.err().unwrap_or(error);
        let message = format!("the graphics card stopped: {}; passes in flight: {}", why.message(), passes.join(", "));
        Error::new("gpu.device_lost", message, "restart; run with the debug layer to find the pass at fault")
    }

    /// Waits until the card has done the work that signals `value`.
    pub(crate) fn wait(&mut self, value: u64) -> Result<()> {
        if self.completed() < value {
            // SAFETY: the event is ours and is waited on right after it is armed.
            unsafe {
                self.fence.SetEventOnCompletion(value, self.event).map_err(|e| self.lost(e))?;
                WaitForSingleObject(self.event, INFINITE);
            }
        }
        // SAFETY: reads why, if, the device was removed.
        unsafe { self.device.GetDeviceRemovedReason() }.map_err(|e| self.lost(e))
    }

    /// Waits until the card has finished everything it was given, and frees what waited for
    /// that. Never inside a frame.
    ///
    /// ```no_run
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// gpu.wait_idle()?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn wait_idle(&mut self) -> Result<()> {
        self.wait(self.submitted)?;
        let done = self.completed();
        self.resources.collect(done);
        Ok(())
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // Nothing may be freed while the card still reads it.
        let _ = self.wait(self.submitted);
        // SAFETY: the event is ours and nothing waits on it any more.
        let _ = unsafe { CloseHandle(self.event) };
        if self.unchecked {
            UNCHECKED.fetch_sub(1, Ordering::SeqCst);
        }
    }
}
