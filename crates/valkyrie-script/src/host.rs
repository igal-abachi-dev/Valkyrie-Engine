//! One module of game code: compiled once, and a fresh instance for every call, so that nothing
//! is kept between calls and nothing one call does can reach the next.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use valkyrie_core::abi::{self, Manifest};
use valkyrie_core::{Error, Hasher64, Result};
use wasmtime::{
    Config, Engine, ExternType, Instance, InstancePre, Linker, Memory, ResourceLimiter, Store, Trap, ValType,
    WasmBacktrace,
};

/// What one call of a game system may use.
///
/// ```
/// let budget = valkyrie_script::Budget::default();
/// assert_eq!(budget.memory_bytes, 64 << 20);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Budget {
    /// How many Wasm instructions, roughly, it may run. Running out stops it at the same
    /// instruction on every machine. 20 million take about 5 ms in a tight loop on a Ryzen 9
    /// 5900X. 1 to any number; the default is 100 million.
    pub fuel: u64,
    /// How large its memory may grow, in bytes, 1 MiB to 4 GiB. The default is 64 MiB.
    pub memory_bytes: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Budget { fuel: 100_000_000, memory_bytes: 64 << 20 }
    }
}

/// The compiler and its settings, one for the process.
static ENGINE: LazyLock<Engine> = LazyLock::new(|| {
    let mut config = Config::new();
    config.consume_fuel(true);
    // Files and lines in the messages of a failure.
    config.wasm_backtrace_details(wasmtime::WasmBacktraceDetails::Enable);
    // The same answers on every processor.
    config.cranelift_nan_canonicalization(true);
    // One memory, so that the budget for it is the budget of the module.
    config.wasm_multi_memory(false);
    config.wasm_relaxed_simd(false);
    config.relaxed_simd_deterministic(true);
    Engine::new(&config).expect("the settings are fixed and go together")
});

/// What the store of one call keeps count of.
struct Fence {
    memory_bytes: usize,
    /// Set when the module asked for more memory than it may have.
    wanted_more: bool,
}

impl ResourceLimiter for Fence {
    fn memory_growing(&mut self, _: usize, desired: usize, _: Option<usize>) -> wasmtime::Result<bool> {
        let fits = desired <= self.memory_bytes;
        self.wanted_more |= !fits;
        Ok(fits)
    }

    fn table_growing(&mut self, _: usize, desired: usize, _: Option<usize>) -> wasmtime::Result<bool> {
        Ok(desired <= 100_000)
    }
}

/// Why a call of a game system gave nothing.
pub(crate) struct Failure {
    pub code: &'static str,
    pub message: String,
}

fn bad_module(message: impl std::fmt::Display) -> Error {
    let fix = "build the game with `valkyrie-game` for the target wasm32-unknown-unknown";
    Error::new("script.bad_module", message.to_string(), fix)
}

/// The exports of the boundary and their types: parameters, then results.
const EXPORTS: [(&str, usize, ValType); 5] = [
    ("vk_version", 0, ValType::I32),
    ("vk_buffer", 1, ValType::I32),
    ("vk_describe", 0, ValType::I64),
    ("vk_run", 2, ValType::I64),
    ("vk_panic", 0, ValType::I64),
];

/// Compiled game code, ready to be called.
pub struct Module {
    pre: InstancePre<Fence>,
    budget: Budget,
    manifest: Manifest,
    hash: u64,
    /// The most memory each system has used so far, in bytes. For reports only.
    memory_used: Vec<AtomicU64>,
}

impl Module {
    /// Compiles a module and asks it what it holds. It may import nothing.
    ///
    /// ```
    /// use valkyrie_script::{Budget, Module};
    ///
    /// let refused = Module::load(b"not wasm", Budget::default()).map(drop).unwrap_err();
    /// assert_eq!(refused.code(), "script.bad_module");
    /// ```
    pub fn load(bytes: &[u8], budget: Budget) -> Result<Module> {
        let module = wasmtime::Module::new(&ENGINE, bytes).map_err(|e| bad_module(format!("{e:#}")))?;
        if let Some(import) = module.imports().next() {
            let message =
                format!("game code may import nothing, and this imports {}.{}", import.module(), import.name());
            return Err(bad_module(message));
        }
        for (name, parameters, result) in EXPORTS {
            let fits = match module.get_export(name) {
                Some(ExternType::Func(f)) => {
                    f.params().len() == parameters
                        && f.params().all(|p| matches!(p, ValType::I32))
                        && f.results().len() == 1
                        && f.results().all(|r| ValType::eq(&r, &result))
                }
                _ => false,
            };
            if !fits {
                return Err(bad_module(format!("the module has no export `{name}` as the boundary has it")));
            }
        }
        if !matches!(module.get_export("memory"), Some(ExternType::Memory(_))) {
            return Err(bad_module("the module does not export its memory"));
        }
        let pre = Linker::new(&ENGINE).instantiate_pre(&module).map_err(|e| bad_module(format!("{e:#}")))?;
        let mut hasher = Hasher64::new();
        hasher.write_bytes(bytes);
        let mut loaded =
            Module { pre, budget, manifest: Manifest::default(), hash: hasher.finish(), memory_used: Vec::new() };

        let failed = |f: Failure| bad_module(f.message);
        let mut call = loaded.start().map_err(failed)?;
        let version: u32 = call.run("vk_version", ()).map_err(failed)?;
        if version != abi::VERSION {
            let message = format!("the module speaks version {version} of the boundary, the engine {}", abi::VERSION);
            let fix = "build the game with this engine's `valkyrie-game`";
            return Err(Error::new("script.wrong_version", message, fix));
        }
        let at: u64 = call.run("vk_describe", ()).map_err(failed)?;
        loaded.manifest = Manifest::decode(&call.read(at).map_err(failed)?)?;
        loaded.memory_used = loaded.manifest.systems.iter().map(|_| AtomicU64::new(0)).collect();
        Ok(loaded)
    }

    /// The components and systems it holds.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// A number for the module's bytes, to tell one build from another.
    pub fn hash(&self) -> u64 {
        self.hash
    }

    /// The most memory the system has used in any call so far, in bytes; 0 before the first.
    /// For reports; nothing is decided by it.
    pub fn memory_used(&self, system: &str) -> u64 {
        let at = self.manifest.systems.iter().position(|s| s.name == system);
        at.map_or(0, |at| self.memory_used[at].load(Ordering::Relaxed))
    }

    /// Runs one system on `input` in an instance of its own and returns what it put out.
    pub(crate) fn call(&self, system: usize, input: &[u8]) -> std::result::Result<Vec<u8>, Failure> {
        let mut call = self.start()?;
        let length = u32::try_from(input.len()).map_err(|_| too_much_memory(self.budget))?;
        let at: u32 = call.run("vk_buffer", length)?;
        call.memory.write(&mut call.store, at as usize, input).map_err(|_| call.failure_of_bytes())?;
        let index = u32::try_from(system).expect("a module has fewer systems than that");
        let out: u64 = call.run("vk_run", (index, length))?;
        let out = call.read(out);
        let used = call.memory.data_size(&call.store) as u64;
        self.memory_used[system].fetch_max(used, Ordering::Relaxed);
        out
    }

    fn start(&self) -> std::result::Result<Call, Failure> {
        let fence = Fence { memory_bytes: self.budget.memory_bytes, wanted_more: false };
        let mut store = Store::new(&ENGINE, fence);
        store.limiter(|fence| fence);
        store.set_fuel(self.budget.fuel).expect("fuel is on");
        let instance = self.pre.instantiate(&mut store).map_err(|e| {
            if store.data().wanted_more {
                too_much_memory(self.budget)
            } else {
                Failure { code: "script.failed", message: format!("the module cannot start: {e:#}") }
            }
        })?;
        let memory = instance.get_memory(&mut store, "memory").expect("checked at load");
        Ok(Call { store, instance, memory, budget: self.budget })
    }
}

/// The function, file and line nearest to where it stopped that are the game's own, rather than
/// the standard library's or the boundary's.
fn place_of(trace: &WasmBacktrace) -> Option<String> {
    let symbols = trace.frames().iter().flat_map(|frame| frame.symbols());
    let theirs = |file: &str| !file.starts_with("/rustc/") && !file.replace('\\', "/").contains("/valkyrie-game/");
    let own = symbols.filter_map(|s| Some((s.name()?, s.file().filter(|f| theirs(f))?, s.line()))).next();
    match own {
        Some((name, file, line)) => {
            let name = name.strip_prefix("__vk_system_").unwrap_or(name);
            let line = line.map(|l| format!(":{l}")).unwrap_or_default();
            Some(format!("in `{name}` ({file}{line})"))
        }
        // Built without debug information: the bare name of the innermost function.
        None => trace.frames().iter().find_map(|f| f.func_name()).map(|name| format!("in `{name}`")),
    }
}

fn too_much_memory(budget: Budget) -> Failure {
    let message = format!("it asked for more than its {} MiB of memory", budget.memory_bytes >> 20);
    Failure { code: "script.out_of_memory", message }
}

/// One instance, for one call.
struct Call {
    store: Store<Fence>,
    instance: Instance,
    memory: Memory,
    budget: Budget,
}

impl Call {
    fn failure_of_bytes(&self) -> Failure {
        let message = "it named bytes outside its own memory".to_string();
        Failure { code: "script.bad_bytes", message }
    }

    fn run<P: wasmtime::WasmParams, R: wasmtime::WasmResults>(
        &mut self,
        name: &str,
        parameters: P,
    ) -> std::result::Result<R, Failure> {
        let function = self.instance.get_typed_func::<P, R>(&mut self.store, name).expect("checked at load");
        function.call(&mut self.store, parameters).map_err(|error| self.explain(&error))
    }

    /// The bytes a `(pointer, length)` pair names.
    fn read(&mut self, pair: u64) -> std::result::Result<Vec<u8>, Failure> {
        let (at, length) = ((pair >> 32) as usize, (pair & 0xffff_ffff) as usize);
        let bytes = at.checked_add(length).and_then(|end| self.memory.data(&self.store).get(at..end));
        match bytes {
            Some(bytes) => Ok(bytes.to_vec()),
            None => Err(self.failure_of_bytes()),
        }
    }

    /// What happened, in words: why it stopped, and where.
    fn explain(&mut self, error: &wasmtime::Error) -> Failure {
        if self.store.data().wanted_more {
            return too_much_memory(self.budget);
        }
        let place = error.downcast_ref::<WasmBacktrace>().and_then(place_of);
        let place = place.unwrap_or_else(|| "somewhere in the module".into());
        match error.downcast_ref::<Trap>() {
            Some(Trap::OutOfFuel) => Failure {
                code: "script.out_of_fuel",
                message: format!("stopped after {} instructions, {place}: does it loop for ever?", self.budget.fuel),
            },
            trap => {
                let what = match trap {
                    Some(Trap::MemoryOutOfBounds) => "it reached outside its memory, as when the stack overflows \
                                                      through recursion without end"
                        .to_string(),
                    Some(trap) => trap.to_string(),
                    None => format!("{error:#}"),
                };
                let said = self.panic().unwrap_or(what);
                let message = format!("{said}, {place}");
                Failure { code: "script.failed", message }
            }
        }
    }

    /// The message, file and line of a panic, when that is what stopped the call.
    fn panic(&mut self) -> Option<String> {
        self.store.set_fuel(1_000_000).ok()?;
        let function = self.instance.get_typed_func::<(), u64>(&mut self.store, "vk_panic").ok()?;
        let pair = function.call(&mut self.store, ()).ok()?;
        let said = self.read(pair).ok()?;
        let said = String::from_utf8_lossy(&said[..said.len().min(2000)]).into_owned();
        (!said.is_empty()).then_some(said)
    }
}
