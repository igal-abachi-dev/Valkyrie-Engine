//! One sentence: what this crate does, and what it leaves to other crates.
//!
//! # Rules
//!
//! - What a caller must never do, and what the crate promises in return.
//! - Errors have a code, a message, the entity, the file and line, and a suggested fix.
//! - Anything that changes the World gives the same result on 1 and 8 threads.
//!
//! # Example
//!
//! ```
//! assert_eq!(valkyrie_example::metres_to_millimetres(2), 2_000);
//! ```

// Remove this line only for a crate on the list in `PLAN.md` section 5.
#![forbid(unsafe_code)]

/// Turns whole metres into millimetres.
///
/// `metres` is a length in metres, from 0 to 4,000,000. The result is in millimetres.
///
/// ```
/// assert_eq!(valkyrie_example::metres_to_millimetres(1), 1_000);
/// ```
pub fn metres_to_millimetres(metres: u32) -> u32 {
    metres * 1_000
}
