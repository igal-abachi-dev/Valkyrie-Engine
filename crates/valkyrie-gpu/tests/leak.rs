//! Making and destroying many resources. Its own test program, so that the memory Windows
//! counts for it is this test's alone.
#![cfg(windows)]

use valkyrie_gpu::{BufferDesc, Format, Gpu, Settings, State, TextureDesc};

#[test]
fn a_thousand_creations_and_deletions_leak_nothing() {
    let mut gpu = Gpu::open(&Settings { debug: true, ..Settings::default() }).expect("a card");
    let round = |gpu: &mut Gpu, count: u32| {
        for _ in 0..count {
            let buffer = gpu.create_buffer(&BufferDesc::new("short", 1 << 20, 16)).unwrap();
            let texture = gpu.create_texture(&TextureDesc::new("short", 256, 256, Format::Rgba8).storage()).unwrap();
            gpu.begin_frame().unwrap();
            gpu.transition(buffer, State::Storage).unwrap();
            gpu.transition(texture, State::Storage).unwrap();
            gpu.destroy_buffer(buffer).unwrap();
            gpu.destroy_texture(texture).unwrap();
            gpu.end_frame().unwrap();
        }
        gpu.wait_idle().unwrap();
    };
    round(&mut gpu, 20);
    let before = gpu.memory();
    round(&mut gpu, 1000);
    let after = gpu.memory();
    assert!(after.by_category.is_empty(), "{:?}", after.by_category);
    // Each round made 1.3 MB; had any been kept, a thousand would show.
    let grown = after.used_by_process.saturating_sub(before.used_by_process);
    assert!(grown < 64 << 20, "{grown} bytes more than after the first 20");
    assert!(gpu.messages().is_empty());
}
