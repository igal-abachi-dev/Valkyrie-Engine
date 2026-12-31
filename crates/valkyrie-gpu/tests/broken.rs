//! A frame with a mistake in it. It has a program of its own: DirectX gives every test of one
//! program the same device, so what its debug layer says here would turn up in another test.
#![cfg(windows)]

use valkyrie_gpu::{BufferDesc, Format, Gpu, Settings, State, TextureDesc};

fn open() -> Gpu {
    Gpu::open(&Settings { debug: true, upload_bytes: 1 << 20, ..Settings::default() }).expect("a card")
}

fn silent(gpu: &mut Gpu) {
    gpu.wait_idle().unwrap();
    let said = gpu.messages();
    assert!(said.is_empty(), "the debug layer said: {said:#?}");
}

#[test]
fn a_frame_with_a_mistake_is_thrown_away_and_the_next_one_works() {
    let mut gpu = open();
    let buffer = gpu.create_buffer(&BufferDesc::new("b", 4, 4)).unwrap();
    let colour = gpu.create_texture(&TextureDesc::new("colour", 8, 8, Format::Rgba8).target()).unwrap();
    gpu.begin_frame().unwrap();
    gpu.transition(colour, State::Target).unwrap();
    gpu.write_buffer(buffer, 0, &[7; 4]).unwrap();
    let lost = gpu.read_buffer(buffer).unwrap();
    gpu.simulate_bad_recording();
    assert_eq!(gpu.end_frame().unwrap_err().code(), "gpu.bad_frame");
    assert_eq!(gpu.take(lost).unwrap_err().code(), "gpu.not_ready");
    gpu.messages();

    gpu.begin_frame().unwrap();
    // The texture never left the state it was in before the frame that was thrown away.
    gpu.transition(colour, State::Target).unwrap();
    gpu.write_buffer(buffer, 0, &[9; 4]).unwrap();
    let back = gpu.read_buffer(buffer).unwrap();
    gpu.end_frame().unwrap();
    assert_eq!(gpu.take(back).unwrap(), [9; 4]);
    silent(&mut gpu);
}
