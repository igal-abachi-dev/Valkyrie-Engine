//! The graphics layer: the only code in the engine that calls DirectX 12.
//!
//! Resources are named by handles with generations, so an old handle is an error and never
//! someone else's memory. Shaders reach resources by their index in one large heap (Shader
//! Model 6.6, `ResourceDescriptorHeap[n]`), and are given those indices and a few numbers as
//! root constants. Nothing here places a barrier by itself: whoever records a frame says what
//! state each resource is to be in, which in the engine is the render graph's job alone.
//!
//! A compute pass, as the render graph would record it:
//!
//! ```no_run
//! use valkyrie_gpu::{BufferDesc, Gpu, Profile, Settings, Shaders, State};
//!
//! let mut gpu = Gpu::open(&Settings::default())?;
//! let shaders = Shaders::new("shaders")?;
//! let double = gpu.compute_pipeline("double", &shaders.compile("double.hlsl", "main", Profile::Compute)?)?;
//! let numbers = gpu.create_buffer(&BufferDesc::new("numbers", 1024, 4))?;
//!
//! gpu.begin_frame()?;
//! gpu.write_buffer(numbers, 0, &[1, 0, 0, 0])?;
//! gpu.transition(numbers, State::Storage)?;
//! let index = gpu.storage_index(numbers)?;
//! gpu.pass("double", |commands| commands.dispatch(double, &[index, 256], [4, 1, 1]))?;
//! let back = gpu.read_buffer(numbers)?;
//! gpu.end_frame()?;
//! assert_eq!(gpu.take(back)?[..4], [2, 0, 0, 0]);
//! # Ok::<(), valkyrie_core::Error>(())
//! ```
//!
//! A mesh shader pass and a ray tracing pass use the same frame: see [`Commands::draw_mesh`]
//! and [`Commands::build_instances`].

#![allow(unsafe_code)] // Calls into DirectX; each with why it is sound.

mod desc;
mod shader;

#[cfg(windows)]
mod commands;
#[cfg(windows)]
mod device;
#[cfg(windows)]
mod frame;
#[cfg(windows)]
mod pipeline;
#[cfg(windows)]
mod resource;
#[cfg(windows)]
mod surface;

pub use desc::{BufferDesc, Category, Cull, Format, MeshPipelineDesc, State, TextureDesc};
pub use shader::{Profile, ShaderError, Shaders};

#[cfg(windows)]
pub use commands::{Commands, RasterPass};
#[cfg(windows)]
pub use device::{Adapter, Gpu, MemoryUse, Settings};
#[cfg(windows)]
pub use frame::{PassTime, Ticket};
#[cfg(windows)]
pub use pipeline::Pipeline;
#[cfg(windows)]
pub use resource::{Accel, AccelInstance, Buffer, Heap, Res, Texture, Triangles};
#[cfg(windows)]
pub use surface::Surface;
