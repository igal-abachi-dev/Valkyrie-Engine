//! The types a component field of a game may have.

use valkyrie_core::StableId;
use valkyrie_core::abi::{Kind, Scalar};

/// A type a field may have: a number, a flag, an ID, or a fixed array of one of those.
pub trait Field: Copy + Default + 'static {
    /// How the engine sees it.
    const KIND: Kind;
    /// Writes the value into `out`, which is exactly `KIND.size()` long.
    fn put(&self, out: &mut [u8]);
    /// The value in `bytes`, which are exactly `KIND.size()` long.
    fn take(bytes: &[u8]) -> Self;
}

/// One value, so that an array of them can be a field.
pub trait Single: Field {
    #[doc(hidden)]
    const SCALAR: Scalar;
}

macro_rules! numbers {
    ($($ty:ty => $scalar:ident),*) => {$(
        impl Field for $ty {
            const KIND: Kind = Kind::one(Scalar::$scalar);

            fn put(&self, out: &mut [u8]) {
                out.copy_from_slice(&self.to_le_bytes());
            }

            fn take(bytes: &[u8]) -> Self {
                <$ty>::from_le_bytes(bytes.try_into().expect("as long as its kind"))
            }
        }

        impl Single for $ty {
            const SCALAR: Scalar = Scalar::$scalar;
        }
    )*};
}

numbers!(u8 => U8, u16 => U16, u32 => U32, u64 => U64, i8 => I8, i16 => I16, i32 => I32, i64 => I64, f32 => F32, f64 => F64);

impl Field for bool {
    const KIND: Kind = Kind::one(Scalar::Bool);

    fn put(&self, out: &mut [u8]) {
        out[0] = u8::from(*self);
    }

    fn take(bytes: &[u8]) -> Self {
        bytes[0] != 0
    }
}

impl Single for bool {
    const SCALAR: Scalar = Scalar::Bool;
}

impl Field for StableId {
    const KIND: Kind = Kind::one(Scalar::Id);

    fn put(&self, out: &mut [u8]) {
        out.copy_from_slice(&self.get().to_le_bytes());
    }

    fn take(bytes: &[u8]) -> Self {
        StableId::new(u64::from_le_bytes(bytes.try_into().expect("as long as its kind")))
    }
}

impl Single for StableId {
    const SCALAR: Scalar = Scalar::Id;
}

impl<T: Single, const N: usize> Field for [T; N]
where
    [T; N]: Default,
{
    const KIND: Kind = Kind::array(T::SCALAR, N as u32);

    fn put(&self, out: &mut [u8]) {
        self.iter().zip(out.chunks_exact_mut(T::SCALAR.size())).for_each(|(v, out)| v.put(out));
    }

    fn take(bytes: &[u8]) -> Self {
        let mut out = Self::default();
        out.iter_mut().zip(bytes.chunks_exact(T::SCALAR.size())).for_each(|(v, bytes)| *v = T::take(bytes));
        out
    }
}
