//! One frame: recording passes, saying what state each resource is in, copying data in and out,
//! timing, and handing the work to the card. Two frames are in flight: recording a frame waits
//! only for the one two before it.

use crate::commands::Commands;
use crate::desc::State;
use crate::device::{FRAMES, Gpu, failed};
use crate::resource::{Accel, Buffer, Res, Texture, raw_buffer};
use valkyrie_core::{Error, Result};
use windows::Win32::Graphics::Direct3D12::*;

/// Passes one frame can hold.
pub(crate) const MOST_PASSES: usize = 128;

/// How long one pass took on the card, in the last frame whose times are known.
///
/// ```
/// use valkyrie_gpu::PassTime;
///
/// let time = PassTime { name: "shadows".into(), milliseconds: 1.5 };
/// assert_eq!(time.name, "shadows");
/// ```
#[derive(Clone, PartialEq, Debug)]
pub struct PassTime {
    /// The pass.
    pub name: String,
    /// Between its first and last command on the card.
    pub milliseconds: f64,
}

/// Bytes on their way back from the card. Give it to [`Gpu::take`].
///
/// ```no_run
/// use valkyrie_gpu::BufferDesc;
///
/// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// let buffer = gpu.create_buffer(&BufferDesc::new("b", 4, 4))?;
/// gpu.begin_frame()?;
/// let coming = gpu.read_buffer(buffer)?;
/// gpu.end_frame()?;
/// assert_eq!(gpu.take(coming)?.len(), 4);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ticket {
    at: usize,
    number: u64,
}

/// What recording a frame has changed here, to be undone if the card never runs it.
#[derive(Default)]
pub(crate) struct Journal {
    /// Each texture's state before each change of it.
    textures: Vec<(Texture, State)>,
    /// Structures first built in this frame.
    pub(crate) built: Vec<Accel>,
}

pub(crate) struct Readback {
    number: u64,
    buffer: ID3D12Resource,
    /// The fence value that says it has arrived.
    value: u64,
    rows: u32,
    row_bytes: u64,
    pitch: u64,
}

/// What one of the frames in flight owns.
pub(crate) struct FrameSlot {
    allocator: ID3D12CommandAllocator,
    value: u64,
    pub(crate) upload: ID3D12Resource,
    pub(crate) upload_at: *mut u8,
    upload_size: u64,
    used: u64,
    times: ID3D12Resource,
    pub(crate) names: Vec<String>,
}

impl FrameSlot {
    pub(crate) fn new(device: &ID3D12Device5, upload_bytes: u64) -> Result<FrameSlot> {
        // SAFETY: makes an object owned by the slot.
        let allocator: ID3D12CommandAllocator =
            unsafe { device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT) }
                .map_err(|e| failed("a command allocator", e))?;
        let size = upload_bytes.max(65_536);
        let upload = raw_buffer(
            device,
            size,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )?;
        let mut upload_at = std::ptr::null_mut();
        // SAFETY: an upload buffer may stay mapped while it lives.
        unsafe { upload.Map(0, None, Some(&mut upload_at)) }.map_err(|e| failed("mapping the upload space", e))?;
        let times = raw_buffer(
            device,
            (2 * MOST_PASSES * size_of::<u64>()) as u64,
            D3D12_HEAP_TYPE_READBACK,
            D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_STATE_COPY_DEST,
        )?;
        let upload_at = upload_at.cast();
        Ok(FrameSlot { allocator, value: 0, upload, upload_at, upload_size: size, used: 0, times, names: Vec::new() })
    }
}

fn native(state: State) -> D3D12_RESOURCE_STATES {
    match state {
        State::Common | State::Present => D3D12_RESOURCE_STATE_COMMON,
        State::ShaderRead => D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE,
        State::Storage => D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        State::Target => D3D12_RESOURCE_STATE_RENDER_TARGET,
        State::DepthWrite => D3D12_RESOURCE_STATE_DEPTH_WRITE,
        State::CopySource => D3D12_RESOURCE_STATE_COPY_SOURCE,
        State::CopyDest => D3D12_RESOURCE_STATE_COPY_DEST,
        State::Indirect => D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
    }
}

/// Borrows the interface for a structure that does not take a reference to it.
fn borrowed<T>(resource: &ID3D12Resource) -> std::mem::ManuallyDrop<Option<T>>
where
    Option<T>: Sized,
{
    // SAFETY: an interface is one pointer; `ManuallyDrop` keeps it from being released twice.
    unsafe { std::mem::transmute_copy(resource) }
}

fn unfit(name: &str, to: State) -> Error {
    let message = format!("`{name}` was not made to be used as {to:?}");
    Error::new("gpu.wrong_state", message, "ask for that use when it is created")
}

fn no_frame() -> Error {
    Error::new("gpu.no_frame", "this can only be done while a frame is recorded", "call `begin_frame` first")
}

impl Gpu {
    fn slot(&self) -> Result<usize> {
        self.recording.ok_or_else(no_frame)
    }

    /// Starts recording a frame, after waiting until the card is done with the one two before.
    ///
    /// ```no_run
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// gpu.begin_frame()?;
    /// gpu.end_frame()?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn begin_frame(&mut self) -> Result<()> {
        if self.recording.is_some() {
            let fix = "end the frame before starting the next";
            return Err(Error::new("gpu.frame_open", "a frame is already being recorded", fix));
        }
        let at = self.next_slot;
        self.wait(self.slots[at].value)?;
        self.read_times(at)?;
        let done = self.completed();
        self.resources.collect(done);
        let slot = &mut self.slots[at];
        slot.used = 0;
        slot.names.clear();
        self.journal = Journal::default();
        self.start_list(at)?;
        self.recording = Some(at);
        Ok(())
    }

    fn start_list(&mut self, slot: usize) -> Result<()> {
        let allocator = &self.slots[slot].allocator;
        // SAFETY: the card is done with this allocator, as its fence was waited for.
        unsafe {
            allocator.Reset().map_err(|e| self.lost(e))?;
            self.list.Reset(allocator, None::<&ID3D12PipelineState>).map_err(|e| self.lost(e))?;
            // The heap comes first: the root signature indexes into it directly.
            self.list.SetDescriptorHeaps(&[Some(self.resources.views.heap.clone())]);
            self.list.SetComputeRootSignature(&self.root);
            self.list.SetGraphicsRootSignature(&self.root);
        }
        Ok(())
    }

    fn read_times(&mut self, at: usize) -> Result<()> {
        let slot = &self.slots[at];
        if slot.value == 0 {
            return Ok(());
        }
        let count = slot.names.len();
        let mut mapped = std::ptr::null_mut();
        // SAFETY: the card has written the times; they are read within the buffer and unmapped.
        unsafe {
            slot.times.Map(0, None, Some(&mut mapped)).map_err(|e| failed("reading the pass times", e))?;
            let ticks = std::slice::from_raw_parts(mapped.cast::<u64>(), 2 * count);
            let per_tick = 1000.0 / self.ticks_per_second as f64;
            self.last_times = (0..count)
                .map(|i| PassTime {
                    name: slot.names[i].clone(),
                    milliseconds: ticks[2 * i + 1].saturating_sub(ticks[2 * i]) as f64 * per_tick,
                })
                .collect();
            slot.times.Unmap(0, None);
        }
        Ok(())
    }

    /// The pass times of the newest finished frame that [`Gpu::begin_frame`] has seen: a frame
    /// or two old.
    ///
    /// ```no_run
    /// let gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// assert!(gpu.pass_times().is_empty());
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn pass_times(&self) -> &[PassTime] {
        &self.last_times
    }

    /// Records one named, timed pass. The name is shown in PIX and in the error if the card
    /// stops. At most 128 passes a frame.
    ///
    /// ```no_run
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// gpu.begin_frame()?;
    /// gpu.pass("nothing", |_| Ok(()))?;
    /// gpu.end_frame()?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn pass<R>(&mut self, name: &str, record: impl FnOnce(&mut Commands) -> Result<R>) -> Result<R> {
        let at = self.slot()?;
        let index = self.slots[at].names.len();
        if index == MOST_PASSES {
            let message = format!("more than {MOST_PASSES} passes in one frame");
            return Err(Error::new("gpu.too_many_passes", message, "put work that belongs together in one pass"));
        }
        self.slots[at].names.push(name.to_string());
        let query = ((at * MOST_PASSES + index) * 2) as u32;
        let label: Vec<u8> = name.bytes().chain([0]).collect();
        // SAFETY: the label is read within its length; the query index is within the heap.
        unsafe {
            // 1 says the label is text in bytes.
            self.list.BeginEvent(1, Some(label.as_ptr().cast()), label.len() as u32);
            self.list.EndQuery(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, query);
        }
        let result = record(&mut Commands { gpu: self });
        // SAFETY: as above.
        unsafe {
            self.list.EndQuery(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, query + 1);
            self.list.EndEvent();
        }
        result
    }

    /// Hands the frame to the card. Does not wait for it.
    ///
    /// ```no_run
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// gpu.begin_frame()?;
    /// gpu.end_frame()?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn end_frame(&mut self) -> Result<()> {
        let at = self.slot()?;
        let slot = &self.slots[at];
        let count = 2 * slot.names.len() as u32;
        // SAFETY: the queries of this slot's passes were all ended, and the buffer holds them.
        unsafe {
            if count > 0 {
                let first = (at * MOST_PASSES * 2) as u32;
                self.list.ResolveQueryData(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, first, count, &slot.times, 0);
            }
        }
        // SAFETY: ends the recording begun by `begin_frame`.
        let closed = unsafe { self.list.Close() };
        self.recording = None;
        self.resources.end_list();
        if let Err(error) = closed {
            return Err(self.throw_away(error));
        }
        self.slots[at].value = self.submit()?;
        self.next_slot = (at + 1) % FRAMES;
        Ok(())
    }

    /// Undoes what recording a frame changed here, when the card will never run it.
    fn throw_away(&mut self, error: windows::core::Error) -> Error {
        // SAFETY: reads why, if, the device was removed.
        if unsafe { self.device.GetDeviceRemovedReason() }.is_err() {
            return self.lost(error);
        }
        for (texture, state) in std::mem::take(&mut self.journal).textures.into_iter().rev() {
            if let Ok(slot) = self.resources.texture_mut(texture) {
                slot.state = state;
            }
        }
        for accel in std::mem::take(&mut self.journal.built) {
            if let Ok(slot) = self.resources.accel_mut(accel) {
                slot.built = false;
            }
        }
        let never = self.submitted + 1;
        for readback in &mut self.readbacks {
            if readback.as_ref().is_some_and(|r| r.value == never) {
                *readback = None;
            }
        }
        let message = format!("the frame had a mistake in it and was thrown away: {}", error.message());
        Error::new("gpu.bad_frame", message, "run with the debug layer to see the mistake")
    }

    /// Makes the frame being recorded one that cannot be run, to test how a program copes.
    #[doc(hidden)]
    pub fn simulate_bad_recording(&mut self) {
        if self.recording.is_some() {
            // SAFETY: closing early only makes the calls that follow errors.
            let _ = unsafe { self.list.Close() };
        }
    }

    /// Puts a resource in the state the coming passes use it in. Entering [`State::Storage`]
    /// again waits for what was written before. In the engine only the render graph calls this.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{BufferDesc, State};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let buffer = gpu.create_buffer(&BufferDesc::new("b", 4, 4))?;
    /// gpu.begin_frame()?;
    /// gpu.transition(buffer, State::Storage)?;
    /// gpu.end_frame()?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn transition(&mut self, of: impl Into<Res>, to: State) -> Result<()> {
        self.slot()?;
        let (resource, from) = match of.into() {
            Res::Buffer(b) => {
                let slot = self.resources.buffer_mut(b)?;
                if matches!(to, State::Target | State::DepthWrite | State::Present) {
                    return Err(unfit(&slot.desc.name, to));
                }
                (slot.resource.clone(), std::mem::replace(&mut slot.state, to))
            }
            Res::Texture(t) => {
                let slot = self.resources.texture_mut(t)?;
                let (drawn, depth) = (slot.desc.target, slot.desc.format.is_depth());
                let fits = match to {
                    State::Target => drawn && !depth,
                    State::DepthWrite => drawn && depth,
                    State::Storage => slot.desc.storage && !depth,
                    State::Present => !depth,
                    State::Indirect => false,
                    State::Common | State::ShaderRead | State::CopySource | State::CopyDest => true,
                };
                if !fits {
                    return Err(unfit(&slot.desc.name, to));
                }
                self.journal.textures.push((t, slot.state));
                (slot.resource.clone(), std::mem::replace(&mut slot.state, to))
            }
            // A structure never changes its state; only its writes are waited for.
            Res::Accel(a) => {
                self.resources.accel(a)?;
                return self.wait_for_writes();
            }
        };
        if native(from) == native(to) {
            if to == State::Storage {
                self.wait_for_writes()?;
            }
            return Ok(());
        }
        let barrier = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: borrowed(&resource),
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: native(from),
                    StateAfter: native(to),
                }),
            },
            ..Default::default()
        };
        // SAFETY: the resource is alive; the states are the ones tracked for it.
        unsafe { self.list.ResourceBarrier(&[barrier]) };
        Ok(())
    }

    /// Says that a placed texture's memory is now its, after another used the same place. A
    /// texture that is drawn into is left in its drawing state with undefined contents.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let desc = TextureDesc::new("t", 64, 64, Format::Rgba8).target();
    /// let heap = gpu.create_heap(gpu.texture_memory(&desc)?.0)?;
    /// let texture = gpu.create_texture_in(heap, 0, &desc)?;
    /// gpu.begin_frame()?;
    /// gpu.activate(texture)?;
    /// gpu.end_frame()?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn activate(&mut self, texture: Texture) -> Result<()> {
        self.slot()?;
        let slot = self.resources.texture(texture)?;
        let (resource, target, depth) = (slot.resource.clone(), slot.desc.target, slot.desc.format.is_depth());
        self.journal.textures.push((texture, slot.state));
        let barrier = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_ALIASING,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Aliasing: std::mem::ManuallyDrop::new(D3D12_RESOURCE_ALIASING_BARRIER {
                    pResourceBefore: std::mem::ManuallyDrop::new(None),
                    pResourceAfter: borrowed(&resource),
                }),
            },
            ..Default::default()
        };
        // SAFETY: the resource is alive.
        unsafe { self.list.ResourceBarrier(&[barrier]) };
        if target {
            self.transition(texture, if depth { State::DepthWrite } else { State::Target })?;
            // SAFETY: a placed target is discarded in its drawing state before first use.
            unsafe { self.list.DiscardResource(&resource, None) };
        }
        Ok(())
    }

    /// Room of `bytes` in this frame's upload space, at a multiple of `align`.
    pub(crate) fn upload_room(&mut self, bytes: u64, align: u64) -> Result<u64> {
        let at = self.slot()?;
        let slot = &mut self.slots[at];
        let start = slot.used.next_multiple_of(align);
        if start + bytes > slot.upload_size {
            let message = format!("{bytes} bytes do not fit the {} bytes of upload space a frame", slot.upload_size);
            let fix = "use `Gpu::upload` outside the frame, or raise `Settings::upload_bytes`";
            return Err(Error::new("gpu.upload_full", message, fix));
        }
        slot.used = start + bytes;
        Ok(start)
    }

    /// Copies `data` into a buffer at `offset`, as part of this frame. Leaves the buffer in the
    /// [`State::CopyDest`] state.
    ///
    /// ```no_run
    /// use valkyrie_gpu::BufferDesc;
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let buffer = gpu.create_buffer(&BufferDesc::new("b", 4, 4))?;
    /// gpu.begin_frame()?;
    /// gpu.write_buffer(buffer, 0, &[1, 2, 3, 4])?;
    /// gpu.end_frame()?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn write_buffer(&mut self, buffer: Buffer, offset: u64, data: &[u8]) -> Result<()> {
        self.fits(buffer, offset, data.len() as u64)?;
        let start = self.upload_room(data.len() as u64, 4)?;
        self.transition(buffer, State::CopyDest)?;
        let slot = &self.slots[self.slot()?];
        let target = &self.resources.buffer(buffer)?.resource;
        // SAFETY: the room was reserved within the mapped upload buffer, and the destination
        // range was checked to lie within the buffer.
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), slot.upload_at.add(start as usize), data.len());
            self.list.CopyBufferRegion(target, offset, &slot.upload, start, data.len() as u64);
        }
        Ok(())
    }

    fn fits(&self, buffer: Buffer, offset: u64, bytes: u64) -> Result<()> {
        let desc = &self.resources.buffer(buffer)?.desc;
        if offset.checked_add(bytes).is_none_or(|end| end > desc.bytes) {
            let message = format!("{bytes} bytes at {offset} do not fit `{}` of {} bytes", desc.name, desc.bytes);
            return Err(Error::new("gpu.out_of_range", message, "stay within the buffer"));
        }
        Ok(())
    }

    /// Copies a large block of data into a buffer now, and waits for the card. For loading;
    /// never inside a frame.
    ///
    /// ```no_run
    /// use valkyrie_gpu::BufferDesc;
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let buffer = gpu.create_buffer(&BufferDesc::new("b", 8, 4))?;
    /// gpu.upload(buffer, 0, &[0; 8])?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn upload(&mut self, buffer: Buffer, offset: u64, data: &[u8]) -> Result<()> {
        if self.recording.is_some() {
            let fix = "upload before the frame, or use `write_buffer` in it";
            return Err(Error::new("gpu.frame_open", "`upload` waits for the card, which a frame must not", fix));
        }
        self.fits(buffer, offset, data.len() as u64)?;
        if data.is_empty() {
            return Ok(());
        }
        let staging = raw_buffer(
            &self.device,
            data.len() as u64,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )?;
        let mut mapped = std::ptr::null_mut();
        // SAFETY: the staging buffer holds the data's length; the destination was checked.
        unsafe {
            staging.Map(0, None, Some(&mut mapped)).map_err(|e| failed("mapping the staging buffer", e))?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), mapped.cast::<u8>(), data.len());
            staging.Unmap(0, None);
        }
        let slot = self.next_slot;
        self.wait(self.submitted)?;
        self.start_list(slot)?;
        let target = &self.resources.buffer(buffer)?.resource;
        // SAFETY: both buffers live until the wait below is over.
        unsafe {
            self.list.CopyBufferRegion(target, offset, &staging, 0, data.len() as u64);
            self.list.Close().map_err(|e| self.lost(e))?;
        }
        let value = self.submit()?;
        self.wait(value)
    }

    /// Copies `data`, rows from the top with no space between, into a whole texture as part of
    /// this frame. Leaves it in the [`State::CopyDest`] state.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let texture = gpu.create_texture(&TextureDesc::new("t", 2, 2, Format::Rgba8))?;
    /// gpu.begin_frame()?;
    /// gpu.write_texture(texture, &[255; 16])?;
    /// gpu.end_frame()?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn write_texture(&mut self, texture: Texture, data: &[u8]) -> Result<()> {
        self.write_texture_mip(texture, 0, data)
    }

    /// Writes one of a texture's sizes: 0 is the full one, each next half as wide and high,
    /// never less than one texel. Every texel is given, row by row.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let texture = gpu.create_texture(&TextureDesc::new("t", 2, 2, Format::Rgba8).mips(2))?;
    /// gpu.begin_frame()?;
    /// gpu.write_texture_mip(texture, 0, &[255; 16])?;
    /// gpu.write_texture_mip(texture, 1, &[255; 4])?;
    /// gpu.end_frame()?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn write_texture_mip(&mut self, texture: Texture, mip: u32, data: &[u8]) -> Result<()> {
        let mips = self.resources.texture(texture)?.desc.mips;
        if mip >= mips {
            let message = format!("size {mip} of a texture with {mips}");
            return Err(Error::new("gpu.out_of_range", message, "write sizes 0 to one less than it has"));
        }
        let (footprint, rows, row_bytes) = self.footprint(texture, mip)?;
        if data.len() as u64 != row_bytes * u64::from(rows) {
            let message = format!("{} bytes were given for a texture of {}", data.len(), row_bytes * u64::from(rows));
            return Err(Error::new("gpu.out_of_range", message, "give every texel once, row by row"));
        }
        // Rows in the copy start at multiples of 256 bytes, the copy itself at 512.
        let pitch = u64::from(footprint.Footprint.RowPitch);
        let start = self.upload_room(pitch * u64::from(rows), 512)?;
        self.transition(texture, State::CopyDest)?;
        let slot = &self.slots[self.slot()?];
        for (row, bytes) in data.chunks_exact(row_bytes as usize).enumerate() {
            // SAFETY: each row lies within the room reserved.
            unsafe {
                let at = slot.upload_at.add((start + row as u64 * pitch) as usize);
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
            }
        }
        let placed = D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: start, ..footprint };
        let target = self.resources.texture(texture)?.resource.clone();
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: borrowed(&slot.upload),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: placed },
        };
        let into = D3D12_TEXTURE_COPY_LOCATION {
            pResource: borrowed(&target),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: mip },
        };
        // SAFETY: both resources are alive and the footprint is the texture's own.
        unsafe { self.list.CopyTextureRegion(&into, 0, 0, 0, &from, None) };
        Ok(())
    }

    fn footprint(&self, texture: Texture, mip: u32) -> Result<(D3D12_PLACED_SUBRESOURCE_FOOTPRINT, u32, u64)> {
        let resource = &self.resources.texture(texture)?.resource;
        let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let (mut rows, mut row_bytes) = (0, 0);
        // SAFETY: asks about one subresource, which the texture has, of a live texture.
        unsafe {
            let desc = resource.GetDesc();
            self.device.GetCopyableFootprints(
                &desc,
                mip,
                1,
                0,
                Some(&mut footprint),
                Some(&mut rows),
                Some(&mut row_bytes),
                None,
            );
        }
        Ok((footprint, rows, row_bytes))
    }

    fn readback(&mut self, bytes: u64) -> Result<ID3D12Resource> {
        raw_buffer(
            &self.device,
            bytes,
            D3D12_HEAP_TYPE_READBACK,
            D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_STATE_COPY_DEST,
        )
    }

    fn ticket(&mut self, readback: Readback) -> Ticket {
        let at = self.readbacks.iter().position(Option::is_none).unwrap_or(self.readbacks.len());
        if at == self.readbacks.len() {
            self.readbacks.push(None);
        }
        self.tickets += 1;
        let number = self.tickets;
        self.readbacks[at] = Some(Readback { number, ..readback });
        Ticket { at, number }
    }

    fn waiting(&self, ticket: Ticket) -> Option<&Readback> {
        self.readbacks.get(ticket.at)?.as_ref().filter(|r| r.number == ticket.number)
    }

    /// Copies a buffer back, as it is at this point of the frame.
    ///
    /// ```no_run
    /// use valkyrie_gpu::BufferDesc;
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let buffer = gpu.create_buffer(&BufferDesc::new("b", 4, 4))?;
    /// gpu.begin_frame()?;
    /// let coming = gpu.read_buffer(buffer)?;
    /// gpu.end_frame()?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn read_buffer(&mut self, buffer: Buffer) -> Result<Ticket> {
        self.slot()?;
        let bytes = self.resources.buffer(buffer)?.desc.bytes;
        let into = self.readback(bytes)?;
        self.transition(buffer, State::CopySource)?;
        // SAFETY: the readback buffer is as large as the source and is kept until taken.
        unsafe { self.list.CopyBufferRegion(&into, 0, &self.resources.buffer(buffer)?.resource, 0, bytes) };
        let value = self.submitted + 1;
        Ok(self.ticket(Readback { number: 0, buffer: into, value, rows: 1, row_bytes: bytes, pitch: bytes }))
    }

    /// Copies a whole texture back; the bytes come as rows from the top with no space between.
    ///
    /// ```no_run
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let texture = gpu.create_texture(&TextureDesc::new("t", 2, 2, Format::Rgba8))?;
    /// gpu.begin_frame()?;
    /// let coming = gpu.read_texture(texture)?;
    /// gpu.end_frame()?;
    /// assert_eq!(gpu.take(coming)?.len(), 16);
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn read_texture(&mut self, texture: Texture) -> Result<Ticket> {
        self.slot()?;
        let (footprint, rows, row_bytes) = self.footprint(texture, 0)?;
        let pitch = u64::from(footprint.Footprint.RowPitch);
        let into = self.readback(pitch * u64::from(rows))?;
        self.transition(texture, State::CopySource)?;
        let source = self.resources.texture(texture)?.resource.clone();
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: borrowed(&source),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: borrowed(&into),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
        };
        // SAFETY: the buffer was sized for the footprint, and both live until the copy has run.
        unsafe { self.list.CopyTextureRegion(&to, 0, 0, 0, &from, None) };
        let value = self.submitted + 1;
        Ok(self.ticket(Readback { number: 0, buffer: into, value, rows, row_bytes, pitch }))
    }

    /// Whether the bytes of a ticket have arrived, so that taking them waits for nothing.
    ///
    /// ```no_run
    /// # fn frame(gpu: &mut valkyrie_gpu::Gpu, coming: valkyrie_gpu::Ticket) {
    /// if gpu.arrived(coming) { /* take it */ }
    /// # }
    /// ```
    pub fn arrived(&self, ticket: Ticket) -> bool {
        let done = self.completed();
        self.waiting(ticket).is_some_and(|r| r.value <= done)
    }

    /// The bytes of a ticket, waiting for them if they are still on their way. Each ticket can
    /// be taken once, after its frame ended.
    ///
    /// ```no_run
    /// # fn after(gpu: &mut valkyrie_gpu::Gpu, coming: valkyrie_gpu::Ticket) -> valkyrie_core::Result<()> {
    /// let bytes = gpu.take(coming)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn take(&mut self, ticket: Ticket) -> Result<Vec<u8>> {
        let value = match self.waiting(ticket) {
            Some(readback) if readback.value <= self.submitted => readback.value,
            _ => {
                let fix = "take each ticket once, after `end_frame`";
                return Err(Error::new("gpu.not_ready", "there is nothing to take for this ticket", fix));
            }
        };
        self.wait(value)?;
        let readback = self.readbacks[ticket.at].take().expect("checked above");
        let mut out = Vec::with_capacity((readback.row_bytes * u64::from(readback.rows)) as usize);
        let mut mapped = std::ptr::null_mut();
        // SAFETY: the card has finished writing; every row lies within the buffer.
        unsafe {
            readback.buffer.Map(0, None, Some(&mut mapped)).map_err(|e| failed("reading back", e))?;
            for row in 0..u64::from(readback.rows) {
                let at = mapped.cast::<u8>().add((row * readback.pitch) as usize);
                out.extend_from_slice(std::slice::from_raw_parts(at, readback.row_bytes as usize));
            }
            readback.buffer.Unmap(0, None);
        }
        Ok(out)
    }

    /// Makes the card stop as a driver fault would, to test how a program copes with it. The
    /// `Gpu` is of no further use. DirectX gives every `Gpu` of one program on the same card
    /// the same device, so this takes it from all of them.
    ///
    /// ```no_run
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// gpu.simulate_loss();
    /// assert_eq!(gpu.begin_frame().and_then(|()| gpu.end_frame()).unwrap_err().code(), "gpu.device_lost");
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn simulate_loss(&mut self) {
        // SAFETY: a call the device offers for exactly this.
        unsafe { self.device.RemoveDevice() };
    }
}
