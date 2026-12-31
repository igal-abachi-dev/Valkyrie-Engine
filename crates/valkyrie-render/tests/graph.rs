//! The graph on the card of this machine, with the debug layer on: anything it says is a failure.
#![cfg(windows)]

use std::cell::Cell;
use valkyrie_gpu::{BufferDesc, Format, Gpu, Pipeline, Profile, Settings, Shaders, State, TextureDesc};
use valkyrie_render::{Executor, Graph, ResourceId, ShaderSet, ShaderStruct, header, shader_struct};

fn open() -> Gpu {
    Gpu::open(&Settings { debug: true, ..Settings::default() }).expect("a card")
}

fn silent(gpu: &mut Gpu) {
    gpu.wait_idle().unwrap();
    let said = gpu.messages();
    assert!(said.is_empty(), "the debug layer said: {said:#?}");
}

fn numbers(bytes: &[u8]) -> Vec<u32> {
    bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect()
}

struct Passes {
    fill: Pipeline,
    add: Pipeline,
    sum: Pipeline,
}

fn passes(gpu: &mut Gpu) -> Passes {
    let shaders = Shaders::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/shaders")).unwrap();
    let mut make = |entry| {
        let code = shaders.compile("graph.hlsl", entry, Profile::Compute).unwrap();
        gpu.compute_pipeline(entry, &code).unwrap()
    };
    Passes { fill: make("fill"), add: make("add"), sum: make("sum") }
}

fn image(name: &str) -> TextureDesc {
    TextureDesc::new(name, 64, 64, Format::R32Uint).storage()
}

/// One pass that runs `pipeline` over a 64 by 64 picture.
fn step<'a>(
    graph: &mut Graph<'a>,
    name: &str,
    pipeline: Pipeline,
    from: Option<ResourceId>,
    into: ResourceId,
    value: u32,
    also: u32,
) {
    let mut pass = graph.pass(name).writes(into, State::Storage);
    if let Some(from) = from {
        pass = pass.reads(from, State::ShaderRead);
    }
    pass.run(move |pass| {
        let from = match from {
            Some(from) => pass.read_index(from)?,
            None => 0,
        };
        let into = pass.storage_index(into)?;
        pass.commands.dispatch(pipeline, &[from, into, value, also], [8, 8, 1])
    });
}

/// Two chains that never live at the same time, each summed into a slot of `sums`.
fn chains<'a>(p: &Passes, graph: &mut Graph<'a>, sums: ResourceId) {
    let zero = graph.pass("zero").writes(sums, State::CopyDest);
    zero.run(|_| Ok(()));
    for (chain, start) in [(0u32, 10u32), (1, 1000)] {
        let first = graph.texture(image(&format!("first {chain}")));
        let second = graph.texture(image(&format!("second {chain}")));
        step(graph, "fill", p.fill, None, first, start, 0);
        step(graph, "add", p.add, Some(first), second, 5, 0);
        step(graph, "sum", p.sum, Some(second), sums, 0, chain);
    }
}

#[test]
fn textures_that_never_live_together_share_memory_and_the_result_is_the_same() {
    let mut gpu = open();
    let p = passes(&mut gpu);
    let sums = gpu.create_buffer(&BufferDesc::new("sums", 8, 0)).unwrap();
    let mut results = Vec::new();
    for sharing in [true, false, true] {
        let mut executor = Executor::new();
        executor.set_memory_sharing(sharing);
        for _ in 0..3 {
            gpu.begin_frame().unwrap();
            gpu.write_buffer(sums, 0, &[0; 8]).unwrap();
            let mut graph = Graph::new();
            let out = graph.import("sums", sums);
            chains(&p, &mut graph, out);
            executor.run(&mut gpu, graph).unwrap();
            let back = gpu.read_buffer(sums).unwrap();
            gpu.end_frame().unwrap();
            results.push(numbers(&gpu.take(back).unwrap()));
        }
        let report = executor.report();
        if sharing {
            assert!(report.texture_bytes < report.unshared_bytes, "{report:?}");
            assert_eq!(report.texture_bytes, report.unshared_bytes / 2);
        } else {
            assert_eq!(report.texture_bytes, report.unshared_bytes);
        }
        assert_eq!(report.passes.len(), 7);
        assert!(report.passes[1].milliseconds.is_some() && report.passes[1].bytes > 0);
        assert!(report.to_text().contains("second 1") && report.to_svg().contains("first 0"));
        executor.release(&mut gpu).unwrap();
        silent(&mut gpu);
    }
    assert!(results.iter().all(|r| *r == [15 * 4096, 1005 * 4096]), "{results:?}");
}

#[test]
fn targets_placed_in_shared_memory_are_ready_to_draw_into() {
    let mut gpu = open();
    let mut executor = Executor::new();
    for _ in 0..3 {
        gpu.begin_frame().unwrap();
        let mut graph = Graph::new();
        let colour = graph.texture(TextureDesc::new("colour", 64, 64, Format::Rgba8).target());
        let depth = graph.texture(TextureDesc::new("depth", 64, 64, Format::Depth32).target());
        graph.pass("clear").writes(colour, State::Target).writes(depth, State::DepthWrite).run(move |pass| {
            let targets = vec![pass.texture(colour)?];
            let depth = Some(pass.texture(depth)?);
            pass.commands.targets(&valkyrie_gpu::RasterPass { targets, depth, clear: true })
        });
        graph.pass("use").reads(colour, State::ShaderRead).reads(depth, State::ShaderRead).run(|_| Ok(()));
        executor.run(&mut gpu, graph).unwrap();
        gpu.end_frame().unwrap();
    }
    silent(&mut gpu);
}

#[test]
fn what_lasts_is_there_next_frame_until_something_says_otherwise() {
    let mut gpu = open();
    let p = passes(&mut gpu);
    let sums = gpu.create_buffer(&BufferDesc::new("sums", 4, 0)).unwrap();
    let mut executor = Executor::new();
    let frame = |gpu: &mut Gpu, executor: &mut Executor, size: u32, value: u32| {
        let valid = Cell::new(false);
        gpu.begin_frame().unwrap();
        gpu.write_buffer(sums, 0, &[0; 4]).unwrap();
        let mut graph = Graph::new();
        let out = graph.import("sums", sums);
        let desc = TextureDesc::new("kept", size, size, Format::R32Uint).storage();
        let (before, now) = graph.history(desc);
        step(&mut graph, "fill", p.fill, None, now, value, 0);
        let flag = &valid;
        graph.pass("sum").reads(before, State::ShaderRead).writes(out, State::Storage).run(move |pass| {
            flag.set(pass.history_valid());
            let (from, into) = (pass.read_index(before)?, pass.storage_index(out)?);
            // Without history there is nothing to read.
            if pass.history_valid() {
                pass.commands.dispatch(p.sum, &[from, into, 0, 0], [8, 8, 1])?;
            }
            Ok(())
        });
        executor.run(gpu, graph).unwrap();
        let back = gpu.read_buffer(sums).unwrap();
        gpu.end_frame().unwrap();
        (valid.get(), numbers(&gpu.take(back).unwrap())[0] / 4096)
    };
    assert_eq!(frame(&mut gpu, &mut executor, 64, 1), (false, 0));
    assert_eq!(frame(&mut gpu, &mut executor, 64, 2), (true, 1));
    assert_eq!(frame(&mut gpu, &mut executor, 64, 3), (true, 2));
    executor.reset_history();
    assert_eq!(frame(&mut gpu, &mut executor, 64, 4), (false, 0));
    assert_eq!(frame(&mut gpu, &mut executor, 64, 5), (true, 4));
    // Another size is another picture.
    assert!(!frame(&mut gpu, &mut executor, 128, 6).0);
    assert!(frame(&mut gpu, &mut executor, 128, 7).0);
    // A frame that does not use it: what it holds is older than the frame before.
    gpu.begin_frame().unwrap();
    executor.run(&mut gpu, Graph::new()).unwrap();
    gpu.end_frame().unwrap();
    assert!(!frame(&mut gpu, &mut executor, 128, 8).0);
    executor.release(&mut gpu).unwrap();
    silent(&mut gpu);
}

#[test]
fn mistakes_in_declarations_are_errors() {
    let mut gpu = open();
    let mut executor = Executor::new();
    let outside = gpu.create_buffer(&BufferDesc::new("outside", 4, 4)).unwrap();
    gpu.begin_frame().unwrap();
    let mut code = |graph: Graph<'_>| executor.run(&mut gpu, graph).err().map(|e| e.code().to_string());

    let mut graph = Graph::new();
    let never = graph.texture(image("never"));
    graph.pass("read").reads(never, State::ShaderRead).run(|_| Ok(()));
    graph.pass("late").writes(never, State::Storage).run(|_| Ok(()));
    assert_eq!(code(graph).as_deref(), Some("render.never_written"));

    let mut graph = Graph::new();
    let a = graph.texture(image("a"));
    graph.pass("wrong way").writes(a, State::ShaderRead).run(|_| Ok(()));
    assert_eq!(code(graph).as_deref(), Some("render.bad_use"));

    let mut graph = Graph::new();
    let a = graph.texture(image("a"));
    graph.pass("first").writes(a, State::Storage).run(|_| Ok(()));
    graph.pass("both").writes(a, State::Storage).reads(a, State::ShaderRead).run(|_| Ok(()));
    assert_eq!(code(graph).as_deref(), Some("render.bad_use"));

    let mut graph = Graph::new();
    let (before, _) = graph.history(image("kept"));
    graph.pass("into the past").writes(before, State::Storage).run(|_| Ok(()));
    assert_eq!(code(graph).as_deref(), Some("render.bad_use"));

    let mut graph = Graph::new();
    graph.history(image("twice"));
    graph.history(image("twice"));
    assert_eq!(code(graph).as_deref(), Some("render.bad_use"));

    let mut graph = Graph::new();
    let hidden = graph.import("outside", outside);
    graph.pass("sneaks").run(move |pass| pass.read_index(hidden).map(drop));
    assert_eq!(code(graph).as_deref(), Some("render.undeclared"));

    gpu.end_frame().unwrap();
    silent(&mut gpu);
}

#[test]
fn a_changed_shader_is_rebuilt_alone_and_a_broken_one_keeps_the_old() {
    let mut gpu = open();
    let folder = std::env::temp_dir().join(format!("valkyrie-reload-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let source = |value: &str| {
        "cbuffer C : register(b0) { uint into; };\n[numthreads(1,1,1)]\nvoid main() \
         { RWByteAddressBuffer o = ResourceDescriptorHeap[into]; o.Store(0, VALUE); }\n"
            .replace("VALUE", value)
    };
    std::fs::write(folder.join("changes.hlsl"), source("1")).unwrap();
    std::fs::write(folder.join("stays.hlsl"), source("100")).unwrap();
    let mut set = ShaderSet::new(&folder).unwrap();
    let changes = set.compute(&mut gpu, "changes", "changes.hlsl", "main").unwrap();
    set.compute(&mut gpu, "stays", "stays.hlsl", "main").unwrap();
    let out = gpu.create_buffer(&BufferDesc::new("out", 4, 0)).unwrap();
    let run = |gpu: &mut Gpu| {
        gpu.begin_frame().unwrap();
        gpu.transition(out, State::Storage).unwrap();
        let index = gpu.storage_index(out).unwrap();
        gpu.pass("write", |commands| commands.dispatch(changes, &[index], [1, 1, 1])).unwrap();
        let back = gpu.read_buffer(out).unwrap();
        gpu.end_frame().unwrap();
        numbers(&gpu.take(back).unwrap())[0]
    };
    assert_eq!(run(&mut gpu), 1);
    assert!(set.reload(&mut gpu).unwrap().rebuilt.is_empty());

    // A number no other run has compiled, so that the compiler is asked.
    let fresh = std::process::id().to_string();
    std::fs::write(folder.join("changes.hlsl"), source(&fresh)).unwrap();
    let started = std::time::Instant::now();
    let reloaded = set.reload(&mut gpu).unwrap();
    assert_eq!(run(&mut gpu), std::process::id());
    assert!(started.elapsed().as_secs_f64() < 2.0, "{:?}", started.elapsed());
    assert_eq!(reloaded.rebuilt, ["changes"]);

    std::fs::write(folder.join("changes.hlsl"), source("nonsense")).unwrap();
    let reloaded = set.reload(&mut gpu).unwrap();
    assert_eq!(reloaded.failed[0].code(), "gpu.shader");
    assert!(reloaded.failed[0].to_string().contains("changes.hlsl:3"), "{}", reloaded.failed[0]);
    assert_eq!(run(&mut gpu), std::process::id());
    assert!(set.reload(&mut gpu).unwrap().failed.is_empty(), "reported once");
    std::fs::remove_dir_all(&folder).unwrap();
    silent(&mut gpu);
}

shader_struct! {
    /// Every kind of part, in an order that C buffers would pad.
    struct Mixed {
        a: u32,
        three: [f32; 3],
        b: i32,
        two: [u32; 2],
        four: [f32; 4],
        c: f32,
        rows: [[f32; 4]; 3],
        many: [u32; 5],
    }
}

#[test]
fn a_shader_reads_a_shared_structure_as_rust_wrote_it() {
    let mut gpu = open();
    let folder = std::env::temp_dir().join(format!("valkyrie-shared-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("mixed.hlsli"), header("mixed", &[Mixed::hlsl()])).unwrap();
    let words = Mixed::BYTES / 4;
    let shader = "#include \"mixed.hlsli\"\ncbuffer C : register(b0) { uint from; uint into; };\n\
         [numthreads(1,1,1)]\nvoid main()\n{\n\
         StructuredBuffer<Mixed> m = ResourceDescriptorHeap[from];\n\
         RWStructuredBuffer<uint> o = ResourceDescriptorHeap[into];\n\
         Mixed x = m[1];\n\
         uint n = 0;\n\
         o[n++] = x.a;\n\
         for (uint i = 0; i < 3; i++) o[n++] = asuint(x.three[i]);\n\
         o[n++] = x.b;\n\
         for (uint i = 0; i < 2; i++) o[n++] = x.two[i];\n\
         for (uint i = 0; i < 4; i++) o[n++] = asuint(x.four[i]);\n\
         o[n++] = asuint(x.c);\n\
         for (uint r = 0; r < 3; r++) for (uint i = 0; i < 4; i++) o[n++] = asuint(x.rows[r][i]);\n\
         for (uint i = 0; i < 5; i++) o[n++] = x.many[i];\n}\n";
    std::fs::write(folder.join("read.hlsl"), shader).unwrap();
    let code = Shaders::new(&folder).unwrap().compile("read.hlsl", "main", Profile::Compute).unwrap();
    let read = gpu.compute_pipeline("read", &code).unwrap();

    let value = |seed: f32| Mixed {
        a: seed as u32 + 1,
        three: [seed + 2.0, seed + 3.0, seed + 4.0],
        b: -(seed as i32) - 5,
        two: [seed as u32 + 6, seed as u32 + 7],
        four: [seed + 8.0, seed + 9.0, seed + 10.0, seed + 11.0],
        c: seed + 12.0,
        rows: [[seed + 13.0; 4], [seed + 14.0; 4], [seed + 15.0; 4]],
        many: [1, 2, 3, 4, seed as u32],
    };
    let mut data = Vec::new();
    value(0.0).put(&mut data);
    value(100.0).put(&mut data);
    let from = gpu.create_buffer(&BufferDesc::new("mixed", data.len() as u64, Mixed::BYTES as u32)).unwrap();
    let into = gpu.create_buffer(&BufferDesc::new("words", Mixed::BYTES as u64, 4)).unwrap();
    gpu.upload(from, 0, &data).unwrap();
    gpu.begin_frame().unwrap();
    gpu.transition(from, State::ShaderRead).unwrap();
    gpu.transition(into, State::Storage).unwrap();
    let indices = [gpu.read_index(from).unwrap(), gpu.storage_index(into).unwrap()];
    gpu.pass("read", |commands| commands.dispatch(read, &indices, [1, 1, 1])).unwrap();
    let back = gpu.read_buffer(into).unwrap();
    gpu.end_frame().unwrap();
    let got = gpu.take(back).unwrap();
    assert_eq!(words, 29);
    assert_eq!(got, data[Mixed::BYTES..]);
    std::fs::remove_dir_all(&folder).unwrap();
    silent(&mut gpu);
}

#[test]
fn two_buffers_of_one_name_are_both_kept_and_none_is_lost() {
    let mut gpu = open();
    let mut executor = Executor::new();
    let in_use = |gpu: &Gpu| gpu.memory().by_category.iter().map(|c| c.1).sum::<u64>();
    let mut after = Vec::new();
    for _ in 0..12 {
        gpu.begin_frame().unwrap();
        let mut graph = Graph::new();
        for _ in 0..2 {
            let buffer = graph.buffer(BufferDesc::new("same", 1 << 20, 4));
            graph.pass("touch").writes(buffer, State::Storage).run(|_| Ok(()));
        }
        executor.run(&mut gpu, graph).unwrap();
        gpu.end_frame().unwrap();
        after.push(in_use(&gpu));
    }
    assert_eq!(after[11], after[3], "{after:?}");
    executor.release(&mut gpu).unwrap();
    for _ in 0..3 {
        gpu.begin_frame().unwrap();
        gpu.end_frame().unwrap();
    }
    assert_eq!(in_use(&gpu), 0);
    silent(&mut gpu);
}

#[test]
fn drawn_targets_that_share_memory_give_the_same_picture() {
    let mut gpu = open();
    let p = passes(&mut gpu);
    let shaders = Shaders::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/shaders")).unwrap();
    let desc = valkyrie_gpu::MeshPipelineDesc {
        name: "cover".into(),
        mesh: shaders.compile("graph.hlsl", "cover", Profile::Mesh).unwrap(),
        pixel: Some(shaders.compile("graph.hlsl", "flat_value", Profile::Pixel).unwrap()),
        targets: vec![Format::R32Uint],
        ..Default::default()
    };
    let cover = gpu.mesh_pipeline(&desc).unwrap();
    let sums = gpu.create_buffer(&BufferDesc::new("sums", 8, 0)).unwrap();
    for sharing in [true, false] {
        let mut executor = Executor::new();
        executor.set_memory_sharing(sharing);
        for frame in 0..3 {
            gpu.begin_frame().unwrap();
            gpu.write_buffer(sums, 0, &[0; 8]).unwrap();
            let mut graph = Graph::new();
            let out = graph.import("sums", sums);
            graph.pass("zero").writes(out, State::CopyDest).run(|_| Ok(()));
            for chain in 0..2u32 {
                let value = 100 * (chain + 1) + frame;
                let target = TextureDesc::new(format!("target {chain}"), 64, 64, Format::R32Uint).target();
                let target = graph.texture(target);
                graph.pass("draw").writes(target, State::Target).run(move |pass| {
                    let targets = vec![pass.texture(target)?];
                    pass.commands.targets(&valkyrie_gpu::RasterPass { targets, depth: None, clear: true })?;
                    pass.commands.draw_mesh(cover, &[0, 0, value, 0], [1, 1, 1])
                });
                step(&mut graph, "sum", p.sum, Some(target), out, 0, chain);
            }
            executor.run(&mut gpu, graph).unwrap();
            let back = gpu.read_buffer(sums).unwrap();
            gpu.end_frame().unwrap();
            let expected = [(100 + frame) * 4096, (200 + frame) * 4096];
            assert_eq!(numbers(&gpu.take(back).unwrap()), expected, "sharing: {sharing}");
        }
        let report = executor.report();
        assert_eq!(report.texture_bytes < report.unshared_bytes, sharing, "{report:?}");
        executor.release(&mut gpu).unwrap();
        silent(&mut gpu);
    }
}
