//! What resources and pipelines are to be like. Plain values with nothing of DirectX in them.

/// What a buffer or a texture is used for, to count memory by.
///
/// ```
/// use valkyrie_gpu::Category;
///
/// assert_eq!(Category::default(), Category::Other);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Category {
    /// Vertices, indices and clusters.
    Geometry,
    /// Textures of surfaces.
    Texture,
    /// Screen-sized images that passes write.
    Target,
    /// Ray tracing structures and the space to build them.
    Accel,
    /// Anything else.
    #[default]
    Other,
}

/// A buffer on the graphics card.
///
/// ```
/// use valkyrie_gpu::BufferDesc;
///
/// let lights = BufferDesc::new("lights", 1024 * 32, 32);
/// assert_eq!(lights.stride, 32);
/// ```
#[derive(Clone, Debug)]
pub struct BufferDesc {
    /// Shown in errors, in PIX and in the debug layer.
    pub name: String,
    /// Size in bytes, at least 1.
    pub bytes: u64,
    /// Bytes per element: shaders read it as a `StructuredBuffer`. 0 reads it as a
    /// `ByteAddressBuffer`. A multiple of 4, at most 2048.
    pub stride: u32,
    /// What it is counted as.
    pub category: Category,
}

impl BufferDesc {
    /// A buffer of `bytes` bytes with elements of `stride` bytes.
    ///
    /// ```
    /// assert_eq!(valkyrie_gpu::BufferDesc::new("indices", 12, 4).bytes, 12);
    /// ```
    pub fn new(name: impl Into<String>, bytes: u64, stride: u32) -> Self {
        BufferDesc { name: name.into(), bytes, stride, category: Category::Other }
    }

    /// The same, counted as `category`.
    ///
    /// ```
    /// use valkyrie_gpu::{BufferDesc, Category};
    ///
    /// let mesh = BufferDesc::new("mesh", 64, 16).counted_as(Category::Geometry);
    /// assert_eq!(mesh.category, Category::Geometry);
    /// ```
    #[must_use]
    pub fn counted_as(mut self, category: Category) -> Self {
        self.category = category;
        self
    }
}

/// The layout of one texel.
///
/// ```
/// use valkyrie_gpu::Format;
///
/// assert_eq!(Format::Rgba16Float.bytes(), 8);
/// assert!(Format::Depth32.is_depth());
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    /// Four bytes from 0 to 1.
    Rgba8,
    /// Four bytes holding colour as screens show it, read by shaders as light: red, green and
    /// blue are decoded, the fourth is not. Only for textures that are read.
    Rgba8Srgb,
    /// Four 16-bit floats.
    Rgba16Float,
    /// One 32-bit float.
    R32Float,
    /// One 32-bit number.
    R32Uint,
    /// Two 32-bit numbers, as the visibility buffer holds.
    Rg32Uint,
    /// Two 16-bit floats, as motion is stored.
    Rg16Float,
    /// A 32-bit depth, for depth testing.
    Depth32,
}

impl Format {
    /// Bytes of one texel.
    ///
    /// ```
    /// assert_eq!(valkyrie_gpu::Format::Rg32Uint.bytes(), 8);
    /// ```
    pub fn bytes(self) -> u32 {
        match self {
            Format::Rgba8
            | Format::Rgba8Srgb
            | Format::R32Float
            | Format::R32Uint
            | Format::Rg16Float
            | Format::Depth32 => 4,
            Format::Rgba16Float | Format::Rg32Uint => 8,
        }
    }

    /// Whether it is a depth format.
    ///
    /// ```
    /// assert!(!valkyrie_gpu::Format::R32Float.is_depth());
    /// ```
    pub fn is_depth(self) -> bool {
        self == Format::Depth32
    }
}

/// A two-dimensional texture.
///
/// ```
/// use valkyrie_gpu::{Format, TextureDesc};
///
/// let ids = TextureDesc::new("visibility", 1920, 1080, Format::Rg32Uint).target();
/// assert!(ids.target && !ids.storage);
/// ```
#[derive(Clone, PartialEq, Debug)]
pub struct TextureDesc {
    /// Shown in errors, in PIX and in the debug layer.
    pub name: String,
    /// Texels across, 1 to 16384.
    pub width: u32,
    /// Texels down, 1 to 16384.
    pub height: u32,
    /// The layout of a texel.
    pub format: Format,
    /// Whether it is drawn into: a render target, or a depth buffer for a depth format.
    pub target: bool,
    /// Whether shaders write it at any texel.
    pub storage: bool,
    /// What it is counted as.
    pub category: Category,
    /// Sizes it holds, each half the one before; 1 is the full size alone. More than 1 only for
    /// textures that are read.
    pub mips: u32,
}

impl TextureDesc {
    /// A texture that shaders read; add [`TextureDesc::target`] or [`TextureDesc::storage`].
    ///
    /// ```
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// assert_eq!(TextureDesc::new("sky", 256, 128, Format::Rgba16Float).width, 256);
    /// ```
    pub fn new(name: impl Into<String>, width: u32, height: u32, format: Format) -> Self {
        let name = name.into();
        let (target, storage, category) = (false, false, Category::Target);
        TextureDesc { name, width, height, format, target, storage, category, mips: 1 }
    }

    /// The same, drawn into.
    ///
    /// ```
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// assert!(TextureDesc::new("depth", 4, 4, Format::Depth32).target().target);
    /// ```
    #[must_use]
    pub fn target(mut self) -> Self {
        self.target = true;
        self
    }

    /// The same, written by shaders.
    ///
    /// ```
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// assert!(TextureDesc::new("light", 4, 4, Format::Rgba8).storage().storage);
    /// ```
    #[must_use]
    pub fn storage(mut self) -> Self {
        self.storage = true;
        self
    }

    /// The same, with smaller versions of itself for reading from afar.
    ///
    /// ```
    /// use valkyrie_gpu::{Format, TextureDesc};
    ///
    /// assert_eq!(TextureDesc::new("bricks", 256, 64, Format::Rgba8Srgb).mips(9).mips, 9);
    /// ```
    #[must_use]
    pub fn mips(mut self, count: u32) -> Self {
        self.mips = count;
        self
    }
}

/// What a resource is being used as. A resource is in one state at a time; the recorder of a
/// frame moves it with `Gpu::transition`, which in the engine only the render graph does.
///
/// ```
/// use valkyrie_gpu::State;
///
/// assert_ne!(State::ShaderRead, State::Storage);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// Not in use.
    Common,
    /// Read by any shader.
    ShaderRead,
    /// Read and written by shaders at any place. Entering it again waits for earlier writes.
    Storage,
    /// Drawn into.
    Target,
    /// Depth tested and written.
    DepthWrite,
    /// Copied from.
    CopySource,
    /// Copied into.
    CopyDest,
    /// Read as the arguments of an indirect call.
    Indirect,
    /// Shown in a window.
    Present,
}

/// Which side of a triangle is left out.
///
/// ```
/// assert_eq!(valkyrie_gpu::Cull::default(), valkyrie_gpu::Cull::None);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cull {
    /// Neither: both sides are drawn.
    #[default]
    None,
    /// The side facing away, for triangles wound counter-clockwise seen from the front, as glTF
    /// has them.
    Back,
}

/// A pipeline that draws with mesh shaders. Depth is reversed: nearer is greater, and the
/// depth buffer is cleared to 0.
///
/// ```
/// use valkyrie_gpu::{Format, MeshPipelineDesc};
///
/// let visibility = MeshPipelineDesc { targets: vec![Format::Rg32Uint], ..MeshPipelineDesc::default() };
/// assert!(visibility.depth.is_none());
/// ```
#[derive(Clone, Debug, Default)]
pub struct MeshPipelineDesc {
    /// Shown in errors and in PIX.
    pub name: String,
    /// The compiled amplification shader, when there is one.
    pub amplify: Option<Vec<u8>>,
    /// The compiled mesh shader.
    pub mesh: Vec<u8>,
    /// The compiled pixel shader, when something is written but depth.
    pub pixel: Option<Vec<u8>>,
    /// The formats drawn into, at most 8.
    pub targets: Vec<Format>,
    /// The depth buffer's format, when depth is tested.
    pub depth: Option<Format>,
    /// Draw only the edges of triangles.
    pub wireframe: bool,
    /// Which side of a triangle is left out.
    pub cull: Cull,
}
