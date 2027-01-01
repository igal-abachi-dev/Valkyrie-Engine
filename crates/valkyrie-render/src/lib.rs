//! Drawing. A frame is a [`Graph`] of passes: each says what it reads and writes, and the
//! graph places the barriers, gives textures that never live at the same time the same memory,
//! and keeps what lasts from one frame to the next. No pass places a barrier of its own, and a
//! pass is only handed what it declared, so one pass can be worked on at a time.
//!
//! ```no_run
//! use valkyrie_gpu::{Format, Gpu, Profile, Shaders, State, TextureDesc};
//! use valkyrie_render::{Executor, Graph};
//!
//! let mut gpu = Gpu::open(&Default::default())?;
//! let code = Shaders::new("shaders")?.compile("sky.hlsl", "main", Profile::Compute)?;
//! let sky = gpu.compute_pipeline("sky", &code)?;
//! let out = gpu.create_texture(&TextureDesc::new("out", 640, 360, Format::Rgba8).storage())?;
//! let mut executor = Executor::new();
//!
//! gpu.begin_frame()?;
//! let mut graph = Graph::new();
//! let image = graph.import("out", out);
//! graph.pass("sky").writes(image, State::Storage).run(move |pass| {
//!     let index = pass.storage_index(image)?;
//!     pass.commands.dispatch(sky, &[index], [80, 45, 1])
//! });
//! executor.run(&mut gpu, graph)?;
//! gpu.end_frame()?;
//! # Ok::<(), valkyrie_core::Error>(())
//! ```

mod camera;
mod compare;
mod decals;
mod deflate;
mod image;
mod lights;
mod material;
mod mesh;
mod overlay;
mod plan;
mod shapes;
mod shared;
mod shot;
mod timeline;

#[cfg(windows)]
mod graph;
#[cfg(windows)]
mod offscreen;
#[cfg(windows)]
mod painter;
#[cfg(windows)]
mod rays;
#[cfg(windows)]
mod reload;
#[cfg(windows)]
mod shading;
#[cfg(windows)]
mod visibility;

pub use camera::{Camera, Instance};
pub use compare::{Comparison, Tolerance, compare};
pub use decals::Decal;
pub use image::Image;
pub use lights::{FogVolume, Grade, Lamp, Lens, Sky, Sun, daylight};
pub use material::{Material, TEXTURE_LARGEST, TextureId, TextureKind};
pub use mesh::{CLUSTER_TRIANGLES, CLUSTER_VERTICES, Cluster, MeshId, MeshRange, Meshes, Vertex};
pub use overlay::{Line, Note};
pub use shapes::{Shape, Shapes};
pub use shared::{ShaderField, ShaderStruct, header};
pub use shot::{Capture, Look};
pub use timeline::{Blend, Blender, Picture, Snapshot, Thing, Timeline};
pub use valkyrie_gpu::PassTime;

#[cfg(windows)]
pub use graph::{Executor, Graph, PassBuilder, PassContext, PassReport, Report, ResourceId};
#[cfg(windows)]
pub use offscreen::{Offscreen, Screen};
#[cfg(windows)]
pub use painter::{Paint, Painter};
#[cfg(windows)]
pub use reload::{MeshRecipe, Reloaded, ShaderSet};
#[cfg(windows)]
pub use visibility::{Geometry, Pictures, Seen, Visibility};
