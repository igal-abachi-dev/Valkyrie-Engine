//! Tests of what the crate promises, through its public interface only. Tests of private
//! details go in a `#[cfg(test)]` module beside the code.

use valkyrie_example::metres_to_millimetres;

#[test]
fn zero_stays_zero() {
    assert_eq!(metres_to_millimetres(0), 0);
}
