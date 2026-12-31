//! Showing pictures in a window: the swap chain, its buffers, and keeping the queue short.

use crate::device::{Gpu, failed};
use crate::resource::Texture;
use crate::{Category, Format, State, TextureDesc};
use std::sync::{Mutex, PoisonError};
use valkyrie_core::{Error, Result};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    DXGI_FEATURE_PRESENT_ALLOW_TEARING, DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_PRESENT_ALLOW_TEARING,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    DXGI_USAGE_SHADER_INPUT, IDXGIFactory5, IDXGISwapChain3,
};
use windows::Win32::System::Threading::WaitForSingleObjectEx;
use windows::core::{BOOL, Interface};

/// Buffers the screen takes turns with.
const BUFFERS: u32 = 3;

/// A window's pictures. Made by [`Gpu::create_surface`] and given back with
/// [`Gpu::destroy_surface`]; one that is only dropped keeps its buffers until the card closes.
///
/// ```no_run
/// # fn show(gpu: &mut valkyrie_gpu::Gpu, window: isize, picture: valkyrie_gpu::Texture) -> valkyrie_core::Result<()> {
/// let mut surface = gpu.create_surface(window, [1280, 720])?;
/// surface.wait();
/// gpu.begin_frame()?;
/// gpu.copy_texture(picture, surface.back_buffer()?)?;
/// gpu.transition(surface.back_buffer()?, valkyrie_gpu::State::Present)?;
/// gpu.end_frame()?;
/// gpu.present(&mut surface, true)?;
/// # Ok(())
/// # }
/// ```
pub struct Surface {
    chain: IDXGISwapChain3,
    buffers: Vec<Texture>,
    size: [u32; 2],
    /// Signalled when the screen can take another frame.
    ready: HANDLE,
    tearing: bool,
}

fn flags(tearing: bool) -> DXGI_SWAP_CHAIN_FLAG {
    let waitable = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
    if tearing { DXGI_SWAP_CHAIN_FLAG(waitable.0 | DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0) } else { waitable }
}

fn sized(size: [u32; 2]) -> Result<()> {
    if size.iter().any(|&s| s == 0 || s > 16384) {
        let message = format!("a surface of {} by {} pixels", size[0], size[1]);
        return Err(Error::new("gpu.bad_texture", message, "give 1 to 16384 a side; keep the old one when minimised"));
    }
    Ok(())
}

impl Surface {
    /// Width and height in pixels.
    ///
    /// ```no_run
    /// # fn size(surface: &valkyrie_gpu::Surface) {
    /// let [width, height] = surface.size();
    /// # }
    /// ```
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Waits until the screen can take another frame, at most a second. Waiting here, before the
    /// frame is made, keeps the delay from input to screen short.
    ///
    /// ```no_run
    /// # fn frame(surface: &valkyrie_gpu::Surface) {
    /// surface.wait();
    /// # }
    /// ```
    pub fn wait(&self) {
        // SAFETY: the handle is the swap chain's and lives as long as the surface.
        unsafe { WaitForSingleObjectEx(self.ready, 1000, true) };
    }

    /// The buffer that the next [`Gpu::present`] shows.
    ///
    /// ```no_run
    /// # fn frame(surface: &valkyrie_gpu::Surface) -> valkyrie_core::Result<()> {
    /// let into = surface.back_buffer()?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn back_buffer(&self) -> Result<Texture> {
        // SAFETY: a plain query of the swap chain.
        let at = unsafe { self.chain.GetCurrentBackBufferIndex() } as usize;
        let missing = || Error::new("gpu.stale_handle", "the surface has no buffers", "resize it again");
        self.buffers.get(at).copied().ok_or_else(missing)
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and nothing waits on it any more.
        let _ = unsafe { CloseHandle(self.ready) };
    }
}

impl Gpu {
    fn adopt(&mut self, chain: &IDXGISwapChain3, size: [u32; 2]) -> Result<Vec<Texture>> {
        let mut desc = TextureDesc::new("screen", size[0], size[1], Format::Rgba8);
        desc.category = Category::Target;
        (0..BUFFERS)
            .map(|at| {
                // SAFETY: the buffer index is within the chain's count.
                let resource = unsafe { chain.GetBuffer(at) }.map_err(|e| failed("a screen buffer", e))?;
                self.add_texture(&desc, resource, false)
            })
            .collect()
    }

    /// Makes the pictures of a window. `window` is its `HWND` as a number, and the window must
    /// outlive the surface.
    ///
    /// ```no_run
    /// # fn open(gpu: &mut valkyrie_gpu::Gpu, window: isize) -> valkyrie_core::Result<()> {
    /// let surface = gpu.create_surface(window, [1280, 720])?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn create_surface(&mut self, window: isize, size: [u32; 2]) -> Result<Surface> {
        sized(size)?;
        let window = HWND(window as *mut _);
        let factory: IDXGIFactory5 = self.factory.cast().map_err(|e| failed("the DXGI factory", e))?;
        let mut allowed = BOOL(0);
        // SAFETY: the answer is written into `allowed`, whose size is given.
        let asked = unsafe {
            factory.CheckFeatureSupport(
                DXGI_FEATURE_PRESENT_ALLOW_TEARING,
                (&raw mut allowed).cast(),
                size_of::<BOOL>() as u32,
            )
        };
        let tearing = asked.is_ok() && allowed.as_bool();
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size[0],
            Height: size[1],
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT | DXGI_USAGE_SHADER_INPUT,
            BufferCount: BUFFERS,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Scaling: DXGI_SCALING_STRETCH,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: flags(tearing).0 as u32,
            ..Default::default()
        };
        let refused = |e| failed("the window's swap chain", e);
        // One at a time in the whole program: DXGI has crashed with a null pointer when several
        // threads made swap chains at once, as the window tests of the engine do.
        static MAKING: Mutex<()> = Mutex::new(());
        let making = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the description lives through the call, and the queue outlives the chain.
        let chain: IDXGISwapChain3 = unsafe { factory.CreateSwapChainForHwnd(&self.queue, window, &desc, None, None) }
            .map_err(refused)?
            .cast()
            .map_err(refused)?;
        // Full screen is a window that covers the screen; DirectX's own switch stays off.
        // SAFETY: a plain setting for this window.
        unsafe { factory.MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER) }.map_err(refused)?;
        drop(making);
        // SAFETY: the chain was made waitable.
        let ready = unsafe {
            chain.SetMaximumFrameLatency(1).map_err(refused)?;
            chain.GetFrameLatencyWaitableObject()
        };
        let buffers = self.adopt(&chain, size)?;
        Ok(Surface { chain, buffers, size, ready, tearing })
    }

    /// A card that stopped is often noticed first when its picture is shown.
    fn screen_failed(&self, what: &str, error: windows::core::Error) -> Error {
        // SAFETY: a plain query.
        match unsafe { self.device.GetDeviceRemovedReason() } {
            Ok(()) => failed(what, error),
            Err(why) => self.lost(why),
        }
    }

    /// Lets go of the buffers. The card must be idle.
    fn release(&mut self, surface: &mut Surface) -> Result<()> {
        for buffer in surface.buffers.drain(..) {
            self.destroy_texture(buffer)?;
        }
        // The chain can only change once nothing holds its buffers.
        self.wait_idle()
    }

    /// Gives the window's pictures another size, as after it was resized. Not between
    /// `begin_frame` and `end_frame`.
    ///
    /// ```no_run
    /// # fn resized(gpu: &mut valkyrie_gpu::Gpu, surface: &mut valkyrie_gpu::Surface) -> valkyrie_core::Result<()> {
    /// gpu.resize_surface(surface, [1920, 1080])?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn resize_surface(&mut self, surface: &mut Surface, size: [u32; 2]) -> Result<()> {
        sized(size)?;
        self.wait_idle()?;
        self.release(surface)?;
        let kept = DXGI_SWAP_CHAIN_FLAG(flags(surface.tearing).0);
        // SAFETY: every reference to the old buffers was dropped above.
        unsafe { surface.chain.ResizeBuffers(BUFFERS, size[0], size[1], DXGI_FORMAT_R8G8B8A8_UNORM, kept) }
            .map_err(|e| self.screen_failed("resizing the screen", e))?;
        surface.buffers = self.adopt(&surface.chain, size)?;
        surface.size = size;
        Ok(())
    }

    /// Shows the back buffer, which must have been left in [`State::Present`] by a frame that
    /// has ended. With `wait_for_screen` the picture changes with the screen's refresh;
    /// without, at once, which may tear and is for measuring.
    ///
    /// ```no_run
    /// # fn show(gpu: &mut valkyrie_gpu::Gpu, surface: &mut valkyrie_gpu::Surface) -> valkyrie_core::Result<()> {
    /// gpu.present(surface, true)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn present(&mut self, surface: &mut Surface, wait_for_screen: bool) -> Result<()> {
        if self.recording.is_some() {
            let fix = "call `end_frame` first";
            return Err(Error::new("gpu.frame_open", "a frame is still being recorded", fix));
        }
        let state = self.resources.texture(surface.back_buffer()?)?.state;
        if !matches!(state, State::Present | State::Common) {
            let message = format!("the screen buffer is left in the {state:?} state");
            return Err(Error::new("gpu.wrong_state", message, "transition it to Present before `end_frame`"));
        }
        let tear = !wait_for_screen && surface.tearing;
        let (interval, flags) = if wait_for_screen { (1, DXGI_PRESENT(0)) } else { (0, DXGI_PRESENT(0)) };
        let flags = if tear { DXGI_PRESENT_ALLOW_TEARING } else { flags };
        // SAFETY: the buffer is in the present state and the queue has all its work.
        unsafe { surface.chain.Present(interval, flags) }
            .ok()
            .map_err(|e| self.screen_failed("showing the picture", e))?;
        // Showing is work on the queue too: waiting for the card must cover it, or a buffer
        // could be let go of while it is still on its way to the screen.
        self.signal().map(drop)
    }

    /// Lets go of a window's pictures. Not between `begin_frame` and `end_frame`.
    ///
    /// ```no_run
    /// # fn close(gpu: &mut valkyrie_gpu::Gpu, surface: valkyrie_gpu::Surface) -> valkyrie_core::Result<()> {
    /// gpu.destroy_surface(surface)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn destroy_surface(&mut self, mut surface: Surface) -> Result<()> {
        self.wait_idle()?;
        self.release(&mut surface)
    }

    /// Records a copy of all of `from` over `to`, which must have the same size and format.
    ///
    /// ```no_run
    /// # fn copy(gpu: &mut valkyrie_gpu::Gpu, from: valkyrie_gpu::Texture, to: valkyrie_gpu::Texture) -> valkyrie_core::Result<()> {
    /// gpu.begin_frame()?;
    /// gpu.copy_texture(from, to)?;
    /// gpu.end_frame()?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn copy_texture(&mut self, from: Texture, to: Texture) -> Result<()> {
        let of = |gpu: &Gpu, t| {
            gpu.resources.texture(t).map(|s| (s.desc.width, s.desc.height, s.desc.format, s.resource.clone()))
        };
        let (from_width, from_height, from_format, source) = of(self, from)?;
        let (width, height, format, destination) = of(self, to)?;
        if (from_width, from_height, from_format) != (width, height, format) {
            let message = "a copy between textures of another size or format";
            return Err(Error::new("gpu.out_of_range", message, "copy between two of the same description"));
        }
        self.transition(from, State::CopySource)?;
        self.transition(to, State::CopyDest)?;
        // SAFETY: both are alive and alike, and were just put into the copy states.
        unsafe { self.list.CopyResource(&destination, &source) };
        Ok(())
    }
}
