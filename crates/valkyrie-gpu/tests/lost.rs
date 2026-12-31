//! A card that stops. Its own test program: every device of a program is the same one.
#![cfg(windows)]

use valkyrie_gpu::{Gpu, Settings};

#[test]
fn a_lost_card_says_what_it_was_doing() {
    let mut gpu = Gpu::open(&Settings { debug: true, ..Settings::default() }).expect("a card");
    gpu.begin_frame().unwrap();
    gpu.pass("shadows of the lamps", |_| Ok(())).unwrap();
    gpu.simulate_loss();
    let error = gpu.end_frame().unwrap_err();
    assert_eq!(error.code(), "gpu.device_lost");
    assert!(error.to_string().contains("shadows of the lamps"), "{error}");
}
