//! Turning DirectX's debug layer on once a device exists would remove that device, so this has
//! a process of its own.
#![cfg(windows)]

use valkyrie_gpu::{Gpu, Settings};

#[test]
fn the_debug_layer_is_refused_once_a_card_is_in_use_without_it() {
    let mut plain = Gpu::open(&Settings { debug: false, ..Settings::default() }).unwrap();
    let debug = Settings { debug: true, ..Settings::default() };
    assert_eq!(Gpu::open(&debug).map(drop).unwrap_err().code(), "gpu.debug_too_late");
    plain.begin_frame().unwrap();
    plain.end_frame().unwrap();
    plain.wait_idle().unwrap();
    drop(plain);
    // With the card let go of, it can be turned on.
    let mut checked = Gpu::open(&debug).unwrap();
    checked.begin_frame().unwrap();
    checked.end_frame().unwrap();
    assert!(checked.messages().is_empty());
}
