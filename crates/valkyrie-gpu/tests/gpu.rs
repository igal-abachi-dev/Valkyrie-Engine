//! On the card of this machine, with DirectX's debug layer on: anything it says is a failure.
#![cfg(windows)]

use valkyrie_gpu::{
    AccelInstance, BufferDesc, Category, Format, Gpu, MeshPipelineDesc, Profile, RasterPass, Settings, Shaders, State,
    TextureDesc, Triangles,
};

fn open() -> Gpu {
    Gpu::open(&Settings { debug: true, upload_bytes: 1 << 20, ..Settings::default() }).expect("a card")
}

fn shaders() -> Shaders {
    Shaders::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/shaders")).expect("the compiler")
}

fn silent(gpu: &mut Gpu) {
    gpu.wait_idle().unwrap();
    let said = gpu.messages();
    assert!(said.is_empty(), "the debug layer said: {said:#?}");
}

fn numbers(bytes: &[u8]) -> Vec<u32> {
    bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect()
}

fn bytes<const N: usize>(numbers: &[[f32; N]]) -> Vec<u8> {
    numbers.iter().flatten().flat_map(|n| n.to_le_bytes()).collect()
}

#[test]
fn a_compute_pass_changes_a_buffer() {
    let mut gpu = open();
    let code = shaders().compile("double.hlsl", "main", Profile::Compute).unwrap();
    let double = gpu.compute_pipeline("double", &code).unwrap();
    let buffer = gpu.create_buffer(&BufferDesc::new("numbers", 400, 4)).unwrap();
    let start: Vec<u8> = (0..100u32).flat_map(u32::to_le_bytes).collect();

    gpu.begin_frame().unwrap();
    gpu.write_buffer(buffer, 0, &start).unwrap();
    gpu.transition(buffer, State::Storage).unwrap();
    let index = gpu.storage_index(buffer).unwrap();
    gpu.pass("double", |commands| commands.dispatch(double, &[index, 100], [2, 1, 1])).unwrap();
    // A second time: it has to see what the first wrote.
    gpu.transition(buffer, State::Storage).unwrap();
    gpu.pass("again", |commands| commands.dispatch(double, &[index, 100], [2, 1, 1])).unwrap();
    let back = gpu.read_buffer(buffer).unwrap();
    gpu.end_frame().unwrap();

    assert_eq!(numbers(&gpu.take(back).unwrap()), (0..100).map(|n| n * 4).collect::<Vec<_>>());
    assert_eq!(gpu.take(back).unwrap_err().code(), "gpu.not_ready");
    silent(&mut gpu);

    // The times are there once the frame is known to be done.
    for _ in 0..2 {
        gpu.begin_frame().unwrap();
        gpu.end_frame().unwrap();
    }
    silent(&mut gpu);
}

#[test]
fn a_mesh_shader_pass_draws_and_the_nearer_triangle_wins() {
    let mut gpu = open();
    let shaders = shaders();
    let desc = MeshPipelineDesc {
        name: "triangles".into(),
        mesh: shaders.compile("triangles.hlsl", "mesh", Profile::Mesh).unwrap(),
        pixel: Some(shaders.compile("triangles.hlsl", "pixel", Profile::Pixel).unwrap()),
        targets: vec![Format::R32Uint],
        depth: Some(Format::Depth32),
        ..MeshPipelineDesc::default()
    };
    let draw = gpu.mesh_pipeline(&desc).unwrap();
    // The first covers the middle and lies nearer: depth is reversed, so it has the greater one.
    let corners =
        [[-0.5, -0.5, 0.8], [0.0, 0.5, 0.8], [0.5, -0.5, 0.8], [-0.9, -0.9, 0.2], [0.0, 0.9, 0.2], [0.9, -0.9, 0.2]];
    let buffer = gpu.create_buffer(&BufferDesc::new("corners", 72, 12).counted_as(Category::Geometry)).unwrap();
    gpu.upload(buffer, 0, &bytes(&corners)).unwrap();
    let ids = gpu.create_texture(&TextureDesc::new("ids", 64, 64, Format::R32Uint).target()).unwrap();
    let depth = gpu.create_texture(&TextureDesc::new("depth", 64, 64, Format::Depth32).target()).unwrap();

    for _ in 0..3 {
        gpu.begin_frame().unwrap();
        gpu.transition(buffer, State::ShaderRead).unwrap();
        gpu.transition(ids, State::Target).unwrap();
        gpu.transition(depth, State::DepthWrite).unwrap();
        let from = gpu.read_index(buffer).unwrap();
        gpu.pass("triangles", |commands| {
            commands.targets(&RasterPass { targets: vec![ids], depth: Some(depth), clear: true })?;
            commands.draw_mesh(draw, &[from, 0, 7], [1, 1, 1])?;
            commands.draw_mesh(draw, &[from, 3, 9], [1, 1, 1])
        })
        .unwrap();
        let back = gpu.read_texture(ids).unwrap();
        gpu.end_frame().unwrap();

        let image = numbers(&gpu.take(back).unwrap());
        assert_eq!(image[32 * 64 + 32], 7, "the nearer triangle");
        assert_eq!(image[60 * 64 + 6], 9, "only the far one reaches here");
        assert_eq!(image[0], 0, "cleared");
    }
    silent(&mut gpu);
}

#[test]
fn a_ray_tracing_pass_hits_what_was_placed() {
    let mut gpu = open();
    let code = shaders().compile("rays.hlsl", "main", Profile::Compute).unwrap();
    let trace = gpu.compute_pipeline("rays", &code).unwrap();
    let corners = [[-0.4f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.4, 0.0, 0.0]];
    let vertices = gpu.create_buffer(&BufferDesc::new("vertices", 36, 12)).unwrap();
    let indices = gpu.create_buffer(&BufferDesc::new("indices", 12, 4)).unwrap();
    gpu.upload(vertices, 0, &bytes(&corners)).unwrap();
    gpu.upload(indices, 0, &[0u32, 1, 2].map(u32::to_le_bytes).concat()).unwrap();
    let triangle = Triangles { vertices, vertex_count: 3, stride: 12, indices, index_count: 3 };
    let shape = gpu.create_triangles_accel("triangle", &triangle).unwrap();
    let scene = gpu.create_instances_accel("scene", 8).unwrap();
    let hits = gpu.create_buffer(&BufferDesc::new("hits", 32, 4)).unwrap();
    let at = |x: f32, id: u32| AccelInstance {
        shape,
        transform: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
        id,
        mask: 0xff,
    };

    // Placed elsewhere each frame: what one frame writes, the card may still be reading.
    let mut coming = Vec::new();
    for frame in 0..4u32 {
        gpu.begin_frame().unwrap();
        if frame == 0 {
            gpu.transition(vertices, State::ShaderRead).unwrap();
            gpu.transition(indices, State::ShaderRead).unwrap();
            gpu.pass("shape", |commands| commands.build_triangles(shape)).unwrap();
        }
        gpu.pass("scene", |commands| commands.build_instances(scene, &[at(frame as f32, 5), at(6.0, 1)])).unwrap();
        gpu.transition(hits, State::Storage).unwrap();
        let (read, write) = (gpu.read_index(scene).unwrap(), gpu.storage_index(hits).unwrap());
        gpu.pass("rays", |commands| commands.dispatch(trace, &[read, write, 8], [1, 1, 1])).unwrap();
        coming.push(gpu.read_buffer(hits).unwrap());
        gpu.end_frame().unwrap();
    }
    for (frame, ticket) in coming.into_iter().enumerate() {
        let mut expected = vec![0; 8];
        expected[frame] = 6;
        expected[6] = 2;
        assert_eq!(numbers(&gpu.take(ticket).unwrap()), expected, "frame {frame}");
    }
    silent(&mut gpu);
}

#[test]
fn ten_thousand_empty_frames_say_nothing() {
    let mut gpu = open();
    for _ in 0..10_000 {
        gpu.begin_frame().unwrap();
        gpu.pass("nothing", |_| Ok(())).unwrap();
        gpu.end_frame().unwrap();
    }
    assert_eq!(gpu.pass_times().len(), 1);
    silent(&mut gpu);
}

#[test]
fn a_handle_that_outlived_its_resource_is_an_error_and_the_card_is_not_disturbed() {
    let mut gpu = open();
    let buffer = gpu.create_buffer(&BufferDesc::new("short lived", 64, 4)).unwrap();
    let texture = gpu.create_texture(&TextureDesc::new("short", 16, 16, Format::Rgba8).storage()).unwrap();
    gpu.begin_frame().unwrap();
    gpu.write_buffer(buffer, 0, &[1; 64]).unwrap();
    gpu.write_texture(texture, &[2; 1024]).unwrap();
    // Destroyed while the frame that uses them is still being recorded.
    gpu.destroy_buffer(buffer).unwrap();
    gpu.destroy_texture(texture).unwrap();
    gpu.end_frame().unwrap();
    assert_eq!(gpu.destroy_buffer(buffer).unwrap_err().code(), "gpu.stale_handle");
    assert_eq!(gpu.read_index(texture).unwrap_err().code(), "gpu.stale_handle");
    // The same place is taken again, under a new generation.
    let next = gpu.create_buffer(&BufferDesc::new("next", 64, 4)).unwrap();
    assert_eq!(gpu.read_index(buffer).unwrap_err().code(), "gpu.stale_handle");
    assert_ne!(next, buffer);
    for _ in 0..3 {
        gpu.begin_frame().unwrap();
        gpu.end_frame().unwrap();
    }
    silent(&mut gpu);
}

#[test]
fn textures_come_back_as_they_went_and_share_placed_memory() {
    let mut gpu = open();
    // 17 texels of 4 bytes: rows that are not a multiple of 256.
    let desc = TextureDesc::new("odd", 17, 5, Format::Rgba8);
    let texture = gpu.create_texture(&desc).unwrap();
    let data: Vec<u8> = (0..17 * 5 * 4).map(|i| (i % 251) as u8).collect();
    gpu.begin_frame().unwrap();
    gpu.write_texture(texture, &data).unwrap();
    let back = gpu.read_texture(texture).unwrap();
    gpu.end_frame().unwrap();
    assert_eq!(gpu.take(back).unwrap(), data);

    let target = TextureDesc::new("shared", 256, 256, Format::Rgba8).target();
    let (bytes, _) = gpu.texture_memory(&target).unwrap();
    let heap = gpu.create_heap(bytes).unwrap();
    let (first, second) =
        (gpu.create_texture_in(heap, 0, &target).unwrap(), gpu.create_texture_in(heap, 0, &target).unwrap());
    for _ in 0..3 {
        gpu.begin_frame().unwrap();
        for texture in [first, second] {
            gpu.activate(texture).unwrap();
            gpu.pass("fill", |commands| {
                commands.targets(&RasterPass { targets: vec![texture], depth: None, clear: true })
            })
            .unwrap();
            gpu.transition(texture, State::ShaderRead).unwrap();
        }
        gpu.end_frame().unwrap();
    }
    let used = gpu.memory();
    let targets = used.by_category.iter().find(|c| c.0 == Category::Target).map_or(0, |c| c.1);
    assert!(targets >= bytes && targets < 2 * bytes + (1 << 20), "one heap counted once: {targets}");
    assert!(used.budget > 0 && used.used_by_process > 0);
    silent(&mut gpu);
}

#[test]
fn mistakes_are_named() {
    let mut gpu = open();
    assert_eq!(gpu.create_buffer(&BufferDesc::new("none", 0, 4)).unwrap_err().code(), "gpu.bad_buffer");
    let big = TextureDesc::new("big", 20_000, 1, Format::Rgba8);
    assert_eq!(gpu.create_texture(&big).unwrap_err().code(), "gpu.bad_texture");
    let buffer = gpu.create_buffer(&BufferDesc::new("small", 8, 4)).unwrap();
    assert_eq!(gpu.pass("outside", |_| Ok(())).unwrap_err().code(), "gpu.no_frame");
    assert_eq!(gpu.upload(buffer, 4, &[0; 8]).unwrap_err().code(), "gpu.out_of_range");
    let texture = gpu.create_texture(&TextureDesc::new("t", 8, 8, Format::Rgba8).target()).unwrap();
    gpu.begin_frame().unwrap();
    assert_eq!(gpu.upload(buffer, 0, &[0; 8]).unwrap_err().code(), "gpu.frame_open");
    assert_eq!(gpu.write_buffer(buffer, 0, &[0; 12]).unwrap_err().code(), "gpu.out_of_range");
    let drawn = gpu.pass("unprepared", |commands| {
        commands.targets(&RasterPass { targets: vec![texture], depth: None, clear: true })
    });
    assert_eq!(drawn.unwrap_err().code(), "gpu.wrong_state");
    gpu.end_frame().unwrap();
    silent(&mut gpu);
}

#[test]
fn a_shader_mistake_is_data_and_a_changed_include_is_compiled_again() {
    let folder = std::env::temp_dir().join(format!("valkyrie-shader-test-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("value.hlsli"), "static const uint VALUE = 1;\n").unwrap();
    let main = "#include \"value.hlsli\"\nRWByteAddressBuffer o : register(u0);\n\
                [numthreads(1,1,1)]\nvoid main() { o.Store(0, VALUE); }\n";
    std::fs::write(folder.join("main.hlsl"), main).unwrap();
    let shaders = Shaders::new(&folder).unwrap();
    let before = shaders.fingerprint("main.hlsl", "main", Profile::Compute);
    let first = shaders.compile("main.hlsl", "main", Profile::Compute).unwrap();
    assert_eq!(shaders.compile("main.hlsl", "main", Profile::Compute).unwrap(), first);

    std::fs::write(folder.join("value.hlsli"), "static const uint VALUE = 2;\n").unwrap();
    assert_ne!(shaders.fingerprint("main.hlsl", "main", Profile::Compute), before);
    assert_ne!(shaders.compile("main.hlsl", "main", Profile::Compute).unwrap(), first);

    std::fs::write(folder.join("value.hlsli"), "static const uint VALUE = oops;\n").unwrap();
    let errors = shaders.check("main.hlsl", "main", Profile::Compute);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].file.ends_with("value.hlsli"), "{errors:?}");
    assert_eq!(errors[0].line, 1);
    assert_eq!(shaders.compile("main.hlsl", "main", Profile::Compute).unwrap_err().code(), "gpu.shader");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn many_threads_may_compile_the_same_new_shader() {
    let folder = std::env::temp_dir().join(format!("valkyrie-race-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    // A number no other run has compiled.
    let main = format!(
        "RWByteAddressBuffer o : register(u0);\n[numthreads(1,1,1)]\nvoid main() {{ o.Store(0, {}); }}\n",
        std::process::id()
    );
    std::fs::write(folder.join("main.hlsl"), main).unwrap();
    let shaders = Shaders::new(&folder).unwrap();
    for round in 0..3 {
        std::fs::write(folder.join("round.hlsl"), format!("#include \"main.hlsl\"\n// {round}\n")).unwrap();
        std::thread::scope(|scope| {
            let made: Vec<_> =
                (0..12).map(|_| scope.spawn(|| shaders.compile("round.hlsl", "main", Profile::Compute))).collect();
            let code: Vec<_> = made.into_iter().map(|t| t.join().unwrap().unwrap()).collect();
            assert!(code.windows(2).all(|w| w[0] == w[1]) && !code[0].is_empty());
        });
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_resource_cannot_be_put_to_a_use_it_was_not_made_for() {
    let mut gpu = open();
    let colour = gpu.create_texture(&TextureDesc::new("colour", 8, 8, Format::Rgba8).target()).unwrap();
    let depth = gpu.create_texture(&TextureDesc::new("depth", 8, 8, Format::Depth32).target()).unwrap();
    let plain = gpu.create_texture(&TextureDesc::new("plain", 8, 8, Format::Rgba8)).unwrap();
    let buffer = gpu.create_buffer(&BufferDesc::new("b", 4, 4)).unwrap();
    gpu.begin_frame().unwrap();
    for (what, to) in
        [(colour, State::DepthWrite), (colour, State::Storage), (depth, State::Target), (plain, State::Target)]
    {
        assert_eq!(gpu.transition(what, to).unwrap_err().code(), "gpu.wrong_state", "{to:?}");
    }
    for to in [State::Target, State::DepthWrite, State::Present] {
        assert_eq!(gpu.transition(buffer, to).unwrap_err().code(), "gpu.wrong_state", "{to:?}");
    }
    // What was refused changed nothing.
    gpu.transition(colour, State::Target).unwrap();
    gpu.transition(depth, State::DepthWrite).unwrap();
    let both = RasterPass { targets: vec![colour], depth: Some(depth), clear: true };
    gpu.pass("fine", |commands| commands.targets(&both)).unwrap();
    gpu.end_frame().unwrap();
    silent(&mut gpu);
}

#[test]
fn a_scene_built_twice_in_one_frame_keeps_each_build() {
    let mut gpu = open();
    let code = shaders().compile("rays.hlsl", "main", Profile::Compute).unwrap();
    let trace = gpu.compute_pipeline("rays", &code).unwrap();
    let corners = [[-0.4f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.4, 0.0, 0.0]];
    let vertices = gpu.create_buffer(&BufferDesc::new("vertices", 36, 12)).unwrap();
    let indices = gpu.create_buffer(&BufferDesc::new("indices", 12, 4)).unwrap();
    gpu.upload(vertices, 0, &bytes(&corners)).unwrap();
    gpu.upload(indices, 0, &[0u32, 1, 2].map(u32::to_le_bytes).concat()).unwrap();
    let triangle = Triangles { vertices, vertex_count: 3, stride: 12, indices, index_count: 3 };
    let shape = gpu.create_triangles_accel("triangle", &triangle).unwrap();
    let scene = gpu.create_instances_accel("scene", 8).unwrap();
    let hits = [0; 2].map(|_| gpu.create_buffer(&BufferDesc::new("hits", 32, 4)).unwrap());

    gpu.begin_frame().unwrap();
    gpu.transition(vertices, State::ShaderRead).unwrap();
    gpu.transition(indices, State::ShaderRead).unwrap();
    gpu.pass("shape", |commands| commands.build_triangles(shape)).unwrap();
    let coming = [(1.0f32, hits[0]), (3.0, hits[1])].map(|(x, into)| {
        let transform = [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let one = AccelInstance { shape, transform, id: 0, mask: 0xff };
        gpu.pass("scene", |commands| commands.build_instances(scene, &[one])).unwrap();
        gpu.transition(into, State::Storage).unwrap();
        let (read, write) = (gpu.read_index(scene).unwrap(), gpu.storage_index(into).unwrap());
        gpu.pass("rays", |commands| commands.dispatch(trace, &[read, write, 8], [1, 1, 1])).unwrap();
        gpu.read_buffer(into).unwrap()
    });
    gpu.end_frame().unwrap();
    let [first, second] = coming.map(|c| numbers(&gpu.take(c).unwrap()));
    assert_eq!(first, [0, 1, 0, 0, 0, 0, 0, 0]);
    assert_eq!(second, [0, 0, 0, 1, 0, 0, 0, 0]);
    silent(&mut gpu);
}

#[test]
fn a_ticket_that_was_taken_stays_taken() {
    let mut gpu = open();
    let [one, two] = [1u32, 2].map(|n| {
        let buffer = gpu.create_buffer(&BufferDesc::new("b", 4, 4)).unwrap();
        gpu.upload(buffer, 0, &n.to_le_bytes()).unwrap();
        buffer
    });
    let read = |gpu: &mut Gpu, buffer| {
        gpu.begin_frame().unwrap();
        let ticket = gpu.read_buffer(buffer).unwrap();
        gpu.end_frame().unwrap();
        ticket
    };
    let first = read(&mut gpu, one);
    assert_eq!(numbers(&gpu.take(first).unwrap()), [1]);
    // The next one takes its place in the list, not its name.
    let second = read(&mut gpu, two);
    assert_ne!(first, second);
    assert!(!gpu.arrived(first));
    assert_eq!(gpu.take(first).unwrap_err().code(), "gpu.not_ready");
    assert_eq!(numbers(&gpu.take(second).unwrap()), [2]);
    silent(&mut gpu);
}

#[test]
fn a_scene_is_not_read_before_it_is_built_or_after_a_shape_of_it_is_gone() {
    let mut gpu = open();
    let vertices = gpu.create_buffer(&BufferDesc::new("vertices", 36, 12)).unwrap();
    let indices = gpu.create_buffer(&BufferDesc::new("indices", 12, 4)).unwrap();
    gpu.upload(vertices, 0, &bytes(&[[-0.4f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.4, 0.0, 0.0]])).unwrap();
    gpu.upload(indices, 0, &[0u32, 1, 2].map(u32::to_le_bytes).concat()).unwrap();
    let triangle = Triangles { vertices, vertex_count: 3, stride: 12, indices, index_count: 3 };
    let shape = gpu.create_triangles_accel("triangle", &triangle).unwrap();
    let scene = gpu.create_instances_accel("scene", 1).unwrap();
    assert_eq!(gpu.read_index(scene).unwrap_err().code(), "gpu.not_readable");
    let transform = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
    let one = AccelInstance { shape, transform, id: 0, mask: 0xff };
    gpu.begin_frame().unwrap();
    gpu.transition(vertices, State::ShaderRead).unwrap();
    gpu.transition(indices, State::ShaderRead).unwrap();
    gpu.pass("shape", |commands| commands.build_triangles(shape)).unwrap();
    gpu.pass("scene", |commands| commands.build_instances(scene, &[one])).unwrap();
    gpu.end_frame().unwrap();
    gpu.read_index(scene).unwrap();
    gpu.destroy_accel(shape).unwrap();
    assert_eq!(gpu.read_index(scene).unwrap_err().code(), "gpu.not_readable");
    silent(&mut gpu);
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

#[test]
fn more_groups_than_the_card_takes_are_refused() {
    let mut gpu = open();
    let code = shaders().compile("double.hlsl", "main", Profile::Compute).unwrap();
    let double = gpu.compute_pipeline("double", &code).unwrap();
    gpu.begin_frame().unwrap();
    let ran = gpu.pass("huge", |commands| commands.dispatch(double, &[0, 0], [70_000, 1, 1]));
    assert_eq!(ran.unwrap_err().code(), "gpu.too_many_groups");
    gpu.end_frame().unwrap();
    silent(&mut gpu);
}
