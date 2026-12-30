//! Spike 7a: the same feature in Luau and Wasm, hot reload, hostile scripts.
use mlua::{Function, Lua, VmState};
use std::cell::RefCell;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};
use wasmtime::*;

const N: usize = 10_000;
const TICKS: u32 = 300;
const BUDGET: Duration = Duration::from_millis(50);

type Columns = Vec<f32>; // N * [x, z, vx, vz, alert]

fn spawn() -> Columns {
    (0..N)
        .flat_map(|i| [(i % 100) as f32 - 50.0, (i / 100) as f32 - 50.0, 0.0, 0.0, 0.0])
        .collect()
}
fn player(t: u32) -> (f32, f32) {
    let w = |p: u32| ((t % p) as f32 / p as f32 - 0.5).abs() * 160.0 - 40.0;
    (w(400), w(300))
}
fn hash(c: &[f32]) -> u64 {
    c.iter().fold(0xCBF2_9CE4_8422_2325, |h, f| (h ^ f.to_bits() as u64).wrapping_mul(0x100_0000_01B3))
}
fn bytes(c: &[f32]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(c.as_ptr().cast(), size_of_val(c)) }
}
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

// ---- Luau ----

struct Luau {
    lua: Lua,
    deadline: Rc<RefCell<Instant>>,
}

impl Luau {
    fn new(source: &str, native: bool, cols: &Rc<RefCell<Columns>>) -> mlua::Result<Luau> {
        let lua = Lua::new();
        lua.enable_jit(native);
        lua.set_memory_limit(64 << 20)?;
        let (get, set) = (cols.clone(), cols.clone());
        lua.globals().set("get", lua.create_function(move |_, (i, f): (usize, usize)| Ok(get.borrow()[i * 5 + f]))?)?;
        lua.globals().set(
            "set",
            lua.create_function(move |_, (i, f, v): (usize, usize, f32)| {
                set.borrow_mut()[i * 5 + f] = v;
                Ok(())
            })?,
        )?;
        lua.sandbox(true)?;
        let deadline = Rc::new(RefCell::new(Instant::now() + Duration::from_secs(3600)));
        let d = deadline.clone();
        lua.set_interrupt(move |_| {
            if Instant::now() > *d.borrow() {
                Err(mlua::Error::runtime("script exceeded its time budget"))
            } else {
                Ok(VmState::Continue)
            }
        });
        lua.load(source).exec()?;
        Ok(Luau { lua, deadline })
    }

    fn arm(&self, budget: Duration) {
        *self.deadline.borrow_mut() = Instant::now() + budget;
    }

    fn tick(&self, cols: &Rc<RefCell<Columns>>, t: u32, calls: bool) -> mlua::Result<()> {
        let (px, pz) = player(t);
        self.arm(Duration::from_secs(5));
        if calls {
            let f: Function = self.lua.globals().get("tick_calls")?;
            f.call::<()>((N, px, pz))
        } else {
            let f: Function = self.lua.globals().get("tick")?;
            let buf = self.lua.create_buffer(bytes(&cols.borrow()))?;
            f.call::<()>((&buf, N, px, pz))?;
            let out = buf.to_vec();
            for (v, b) in cols.borrow_mut().iter_mut().zip(out.chunks_exact(4)) {
                *v = f32::from_le_bytes(b.try_into().unwrap());
            }
            Ok(())
        }
    }

    fn total(&self) -> f64 {
        self.lua.globals().get::<Function>("save").unwrap().call(()).unwrap()
    }
}

// ---- Wasm ----

struct Limits {
    cols: Columns,
    limits: StoreLimits,
}

struct Wasm {
    engine: Engine,
    store: Store<Limits>,
    instance: Instance,
}

fn wasm_engine() -> Engine {
    let mut c = Config::new();
    c.epoch_interruption(true);
    let engine = Engine::new(&c).unwrap();
    let e = engine.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(1));
        e.increment_epoch();
    });
    engine
}

fn build_guest(speed: f32) -> (Vec<u8>, f64) {
    let guest = root().join("guest");
    let speed_rs = guest.join("src/speed.rs");
    std::fs::write(&speed_rs, format!("pub const SPEED: f32 = {speed:.1};\n")).unwrap();
    let target = std::env::var("GUEST_TARGET").expect("set GUEST_TARGET");
    let t = Instant::now();
    let ok = Command::new("cargo")
        .args(["build", "--quiet", "--release", "--target", "wasm32-unknown-unknown", "--target-dir", &target])
        .env("RUSTFLAGS", "-C target-feature=+simd128")
        .current_dir(&guest)
        .status()
        .unwrap();
    assert!(ok.success());
    let secs = t.elapsed().as_secs_f64();
    (std::fs::read(format!("{target}/wasm32-unknown-unknown/release/guest.wasm")).unwrap(), secs)
}

impl Wasm {
    fn new(engine: &Engine, wasm: &[u8], cols: Columns) -> Wasm {
        let module = Module::new(engine, wasm).unwrap();
        let limits = StoreLimitsBuilder::new().memory_size(64 << 20).build();
        let mut store = Store::new(engine, Limits { cols, limits });
        store.limiter(|s| &mut s.limits);
        store.set_epoch_deadline(5000);
        let mut linker = Linker::new(engine);
        linker.func_wrap("host", "get", |c: Caller<'_, Limits>, i: u32, f: u32| c.data().cols[(i * 5 + f) as usize]).unwrap();
        linker
            .func_wrap("host", "set", |mut c: Caller<'_, Limits>, i: u32, f: u32, v: f32| {
                c.data_mut().cols[(i * 5 + f) as usize] = v;
            })
            .unwrap();
        let instance = linker.instantiate(&mut store, &module).unwrap();
        Wasm { engine: engine.clone(), store, instance }
    }

    fn tick(&mut self, t: u32, calls: bool) {
        let (px, pz) = player(t);
        self.store.set_epoch_deadline(5000);
        let name = if calls { "tick_calls" } else { "tick" };
        let f = self.instance.get_typed_func::<(u32, f32, f32), ()>(&mut self.store, name).unwrap();
        if calls {
            f.call(&mut self.store, (N as u32, px, pz)).unwrap();
        } else {
            let at = self.instance.get_typed_func::<(), u32>(&mut self.store, "columns").unwrap();
            let at = at.call(&mut self.store, ()).unwrap() as usize;
            let memory = self.instance.get_memory(&mut self.store, "memory").unwrap();
            let (data, host) = memory.data_and_store_mut(&mut self.store);
            data[at..at + N * 20].copy_from_slice(bytes(&host.cols));
            f.call(&mut self.store, (N as u32, px, pz)).unwrap();
            let (data, host) = memory.data_and_store_mut(&mut self.store);
            for (v, b) in host.cols.iter_mut().zip(data[at..at + N * 20].chunks_exact(4)) {
                *v = f32::from_le_bytes(b.try_into().unwrap());
            }
        }
    }

    fn total(&mut self) -> u32 {
        let f = self.instance.get_typed_func::<(), u32>(&mut self.store, "save").unwrap();
        f.call(&mut self.store, ()).unwrap()
    }

    fn hostile(&mut self, name: &str) -> (bool, f64, String) {
        self.store.set_epoch_deadline(BUDGET.as_millis() as u64);
        let f = self.instance.get_typed_func::<(), ()>(&mut self.store, name).unwrap();
        let t = Instant::now();
        let r = f.call(&mut self.store, ());
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        match r {
            Ok(()) => (false, ms, "returned".into()),
            Err(e) => (true, ms, e.root_cause().to_string().lines().next().unwrap_or("").to_string()),
        }
    }
}

fn main() {
    let source = std::fs::read_to_string(root().join("scripts/guards.luau")).unwrap();
    let engine = wasm_engine();
    let (wasm, first_build) = build_guest(3.0);

    println!("== cost per tick, {N} entities");
    for (name, native) in [("luau interpreted", false), ("luau native", true)] {
        for calls in [false, true] {
            let mut run_hashes = Vec::new();
            let mut ms = 0.0;
            for _ in 0..2 {
                let cols = Rc::new(RefCell::new(spawn()));
                let vm = Luau::new(&source, native, &cols).unwrap();
                let t = Instant::now();
                for k in 0..TICKS {
                    vm.tick(&cols, k, calls).unwrap();
                }
                ms = t.elapsed().as_secs_f64() * 1000.0 / TICKS as f64;
                run_hashes.push(hash(&cols.borrow()));
            }
            println!(
                "{name:17} {:8} ms={ms:.3} repeatable={} hash={:016x}",
                if calls { "calls" } else { "batched" },
                run_hashes[0] == run_hashes[1],
                run_hashes[0]
            );
        }
    }
    for calls in [false, true] {
        let mut run_hashes = Vec::new();
        let mut ms = 0.0;
        for _ in 0..2 {
            let mut vm = Wasm::new(&engine, &wasm, spawn());
            let t = Instant::now();
            for k in 0..TICKS {
                vm.tick(k, calls);
            }
            ms = t.elapsed().as_secs_f64() * 1000.0 / TICKS as f64;
            run_hashes.push(hash(&vm.store.data().cols));
        }
        println!(
            "{:17} {:8} ms={ms:.3} repeatable={} hash={:016x}",
            "wasm (wasmtime)",
            if calls { "calls" } else { "batched" },
            run_hashes[0] == run_hashes[1],
            run_hashes[0]
        );
    }

    println!("== hot reload (speed 3 -> 5 at tick 150)");
    {
        let cols = Rc::new(RefCell::new(spawn()));
        let mut vm = Luau::new(&source, true, &cols).unwrap();
        for k in 0..150 {
            vm.tick(&cols, k, false).unwrap();
        }
        let before = vm.total();
        let t = Instant::now();
        let next = Luau::new(&source.replace("local SPEED = 3.0", "local SPEED = 5.0"), true, &cols).unwrap();
        next.lua.globals().get::<Function>("load").unwrap().call::<()>(before).unwrap();
        vm = next;
        let reload_ms = t.elapsed().as_secs_f64() * 1000.0;
        let kept = vm.total() == before;
        for k in 150..300 {
            vm.tick(&cols, k, false).unwrap();
        }
        println!("luau reload_ms={reload_ms:.2} state_kept={kept} alerts {before} -> {}", vm.total());
    }
    {
        let mut vm = Wasm::new(&engine, &wasm, spawn());
        for k in 0..150 {
            vm.tick(k, false);
        }
        let before = vm.total();
        let (new_wasm, build_s) = build_guest(5.0);
        let t = Instant::now();
        let cols = std::mem::take(&mut vm.store.data_mut().cols);
        let mut next = Wasm::new(&vm.engine, &new_wasm, cols);
        let f = next.instance.get_typed_func::<u32, ()>(&mut next.store, "load").unwrap();
        f.call(&mut next.store, before).unwrap();
        vm = next;
        let load_ms = t.elapsed().as_secs_f64() * 1000.0;
        let kept = vm.total() == before;
        for k in 150..300 {
            vm.tick(k, false);
        }
        println!(
            "wasm reload: compile_s={build_s:.2} (first build {first_build:.2}) load_ms={load_ms:.2} size_bytes={} state_kept={kept} alerts {before} -> {}",
            new_wasm.len(),
            vm.total()
        );
        build_guest(3.0);
    }

    println!("== hostile scripts, {} ms budget", BUDGET.as_millis());
    let cases = [
        ("infinite loop", "function go() while true do end end"),
        ("loop that swallows errors", "function go() while true do pcall(function() while true do end end) end end"),
        ("memory bomb", "function go() local t = {} while true do t[#t+1] = buffer.create(1000000) end end"),
        ("runtime error", "function go() local x: any = nil return x.field end"),
        (
            "slow pattern match",
            "function go() return string.find(string.rep('a', 3000), '.-.-.-b$') end",
        ),
    ];
    for (name, src) in cases {
        let cols = Rc::new(RefCell::new(spawn()));
        let vm = Luau::new(src, true, &cols).unwrap();
        vm.arm(BUDGET);
        let t = Instant::now();
        let r = vm.lua.globals().get::<Function>("go").unwrap().call::<()>(());
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let note = r.as_ref().err().map(|e| e.to_string().lines().next().unwrap_or("").to_string()).unwrap_or_else(|| "returned normally".into());
        // The same VM must still work afterwards.
        vm.arm(BUDGET);
        let alive = vm.lua.load("return 1 + 1").eval::<i32>().is_ok_and(|v| v == 2);
        println!("luau {name:27} stopped={} after_ms={ms:.0} vm_reusable={alive} : {note}", r.is_err());
    }
    for (name, export) in [("infinite loop", "spin"), ("memory bomb", "bomb"), ("runtime error", "crash")] {
        let mut vm = Wasm::new(&engine, &wasm, spawn());
        let (stopped, ms, note) = vm.hostile(export);
        vm.tick(0, false);
        println!("wasm {name:27} stopped={stopped} after_ms={ms:.0} vm_reusable=true : {note}");
    }
    println!("host survived all cases");
}
