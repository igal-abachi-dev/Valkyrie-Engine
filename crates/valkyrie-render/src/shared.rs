//! Structures that Rust writes and shaders read: written once, here, with the HLSL made from
//! them. All their parts are 4 bytes wide, so both sides lay them out the same: one after the
//! other with nothing between.

/// A part of a shared structure.
///
/// ```
/// use valkyrie_render::ShaderField;
///
/// assert_eq!(<[f32; 3] as ShaderField>::declare("place"), "float3 place;");
/// ```
pub trait ShaderField {
    /// The HLSL that declares a field of this kind called `name`.
    fn declare(name: &str) -> String;

    /// Appends the bytes a shader reads.
    fn put(&self, out: &mut Vec<u8>);
}

macro_rules! scalar {
    ($rust:ty, $hlsl:literal) => {
        impl ShaderField for $rust {
            fn declare(name: &str) -> String {
                format!("{} {name};", $hlsl)
            }

            fn put(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
        }

        impl<const N: usize> ShaderField for [$rust; N] {
            fn declare(name: &str) -> String {
                match N {
                    2..=4 => format!("{}{N} {name};", $hlsl),
                    _ => format!("{} {name}[{N}];", $hlsl),
                }
            }

            fn put(&self, out: &mut Vec<u8>) {
                self.iter().for_each(|part| part.put(out));
            }
        }
    };
}

scalar!(f32, "float");
scalar!(u32, "uint");
scalar!(i32, "int");

/// Rows of four numbers.
impl<const N: usize> ShaderField for [[u32; 4]; N] {
    fn declare(name: &str) -> String {
        format!("uint4 {name}[{N}];")
    }

    fn put(&self, out: &mut Vec<u8>) {
        self.iter().for_each(|row| row.put(out));
    }
}

/// Rows of four, as for a transform of three rows and four columns.
impl<const N: usize> ShaderField for [[f32; 4]; N] {
    fn declare(name: &str) -> String {
        format!("float4 {name}[{N}];")
    }

    fn put(&self, out: &mut Vec<u8>) {
        self.iter().for_each(|row| row.put(out));
    }
}

/// A structure both sides know; made by [`shader_struct!`](crate::shader_struct).
///
/// ```
/// use valkyrie_render::{ShaderStruct, shader_struct};
///
/// shader_struct! {
///     /// A lamp.
///     pub struct Lamp {
///         /// Where, in m.
///         place: [f32; 3],
///         /// How far its light reaches, in m.
///         reach: f32,
///     }
/// }
/// assert_eq!(Lamp::hlsl(), "struct Lamp\n{\n    float3 place;\n    float reach;\n};\n");
/// let mut bytes = Vec::new();
/// Lamp { place: [1.0, 2.0, 3.0], reach: 4.0 }.put(&mut bytes);
/// assert_eq!(bytes.len(), Lamp::BYTES);
/// ```
pub trait ShaderStruct {
    /// Bytes one takes, which is the stride of a buffer of them.
    const BYTES: usize;

    /// The HLSL declaration.
    fn hlsl() -> String;

    /// Appends the bytes a shader reads.
    fn put(&self, out: &mut Vec<u8>);
}

/// Declares a structure that Rust writes and shaders read; see [`ShaderStruct`]. Fields are
/// `f32`, `u32`, `i32`, arrays of them, or rows of `[f32; 4]`.
#[macro_export]
macro_rules! shader_struct {
    (
        $(#[$about:meta])*
        $visible:vis struct $name:ident {
            $( $(#[$of:meta])* $field:ident : $kind:ty ),+ $(,)?
        }
    ) => {
        $(#[$about])*
        #[repr(C)]
        #[derive(Clone, Copy, PartialEq, Debug)]
        $visible struct $name {
            $( $(#[$of])* pub $field: $kind ),+
        }

        // So that one declared structure can be a field of another.
        impl $crate::ShaderField for $name {
            fn declare(name: &str) -> String {
                format!("{} {name};", stringify!($name))
            }

            fn put(&self, out: &mut Vec<u8>) {
                <$name as $crate::ShaderStruct>::put(self, out);
            }
        }

        impl $crate::ShaderStruct for $name {
            const BYTES: usize = ::core::mem::size_of::<$name>();

            fn hlsl() -> String {
                let mut text = format!("struct {}\n{{\n", stringify!($name));
                $(
                    text.push_str("    ");
                    text.push_str(&<$kind as $crate::ShaderField>::declare(stringify!($field)));
                    text.push('\n');
                )+
                text.push_str("};\n");
                text
            }

            fn put(&self, out: &mut Vec<u8>) {
                $( $crate::ShaderField::put(&self.$field, out); )+
            }
        }
    };
}

/// A file of HLSL declaring the given structures, as kept beside the shaders.
///
/// ```
/// use valkyrie_render::header;
///
/// let text = header("lamps", &["struct Lamp\n{\n    float reach;\n};\n".into()]);
/// assert!(text.starts_with("// Made from the Rust declarations"));
/// assert!(text.contains("#ifndef VALKYRIE_LAMPS\n"));
/// ```
pub fn header(name: &str, structures: &[String]) -> String {
    let guard = format!("VALKYRIE_{}", name.to_uppercase());
    let mut text = format!("// Made from the Rust declarations; do not edit.\n#ifndef {guard}\n#define {guard}\n");
    for structure in structures {
        text.push('\n');
        text.push_str(structure);
    }
    text.push_str("\n#endif\n");
    text
}
