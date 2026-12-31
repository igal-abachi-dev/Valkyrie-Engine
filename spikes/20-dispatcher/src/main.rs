//! M3-02: who should run PhysX's tasks?
//!
//!     dispatcher MODE THREADS GAMEWORK [TICKS]
//!
//! MODE: `physx-sleep`, `physx-yield` (PhysX's own workers), `rayon-wait` (the engine's pool,
//! the stepping thread outside it sleeps), `rayon-help` (the engine's pool, the stepping
//! thread is one of its workers and helps while it waits). THREADS: workers of the pool
//! and of PhysX. GAMEWORK: milliseconds of other work per tick and pool thread.

use rayon::ThreadPool;
use std::ffi::c_void;
use std::hint::black_box;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

type Submit = extern "C" fn(*mut c_void, *mut c_void);
type Help = extern "C" fn(*mut c_void);

unsafe extern "C" {
    fn arena_create(threads: i32, wait: i32, submit: Option<Submit>, context: *mut c_void) -> *mut c_void;
    fn arena_run_task(task: *mut c_void);
    fn arena_step(arena: *mut c_void, help: Option<Help>);
    fn arena_hash(arena: *mut c_void) -> u64;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn GetProcessTimes(process: *mut c_void, c: *mut u64, e: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}

/// Processor time of this process so far, in seconds.
fn processor_seconds() -> f64 {
    let (mut created, mut ended, mut kernel, mut user) = (0, 0, 0, 0);
    // SAFETY: four valid places for the 64-bit times of this very process.
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut ended, &mut kernel, &mut user) };
    (kernel + user) as f64 * 1e-7
}

/// A pointer PhysX or this program may hand to another thread.
#[derive(Clone, Copy)]
struct Send_(*mut c_void);
// SAFETY: a PhysX task is made to be run by any thread; the arena is only stepped by one at a time.
unsafe impl Send for Send_ {}
// SAFETY: as above; the closure that shares it only passes it on to one stepping thread.
unsafe impl Sync for Send_ {}
impl Send_ {
    fn get(self) -> *mut c_void {
        self.0
    }
}

extern "C" fn submit(context: *mut c_void, task: *mut c_void) {
    // SAFETY: the context is the pool, which outlives the arena.
    let pool = unsafe { &*(context as *const ThreadPool) };
    let task = Send_(task);
    // SAFETY: each submitted task is run and released exactly once.
    pool.spawn(move || unsafe { arena_run_task(task.get()) });
}

extern "C" fn help(_: *mut c_void) {
    if rayon::yield_now() != Some(rayon::Yield::Executed) {
        std::thread::yield_now();
    }
}

/// A fixed amount of arithmetic; `rounds` is calibrated to half a millisecond.
fn work(rounds: u64) -> u64 {
    (0..rounds).fold(1u64, |x, i| black_box(x.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ i))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args[0].as_str();
    let threads: usize = args[1].parse().expect("threads");
    let gamework: usize = args[2].parse().expect("milliseconds");
    let ticks: usize = args.get(3).map_or(1800, |t| t.parse().expect("ticks"));

    let began = Instant::now();
    black_box(work(20_000_000));
    let half_ms = (20_000_000.0 / (began.elapsed().as_secs_f64() * 2000.0)) as u64;

    let pool = Arc::new(rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("pool"));
    let context = Arc::as_ptr(&pool) as *mut c_void;
    let rayon_mode = mode.starts_with("rayon");
    let wait = i32::from(mode == "physx-yield");
    // SAFETY: the pool lives until the end of main; the arena is never freed before that.
    let arena = Send_(unsafe { arena_create(threads as i32, wait, rayon_mode.then_some(submit as Submit), context) });

    let chunks = gamework * 2 * threads;
    let left = Arc::new(AtomicUsize::new(0));
    let (mut step_ms, mut frame_ms, mut hash) = (Vec::new(), Vec::new(), 0u64);
    let (start, cpu) = (Instant::now(), processor_seconds());
    for tick in 0..ticks {
        let frame = Instant::now();
        // The other work of this frame: given to the pool first, as a game's systems would be.
        left.store(chunks, Ordering::SeqCst);
        for _ in 0..chunks {
            let left = left.clone();
            pool.spawn(move || {
                black_box(work(half_ms));
                left.fetch_sub(1, Ordering::SeqCst);
            });
        }
        let step = Instant::now();
        // SAFETY (all arms): the arena is valid and stepped by one thread at a time.
        match mode {
            "rayon-help" => pool.install(|| unsafe { arena_step(arena.get(), Some(help as Help)) }),
            _ => unsafe { arena_step(arena.get(), None) },
        }
        step_ms.push(step.elapsed().as_secs_f64() * 1000.0);
        while left.load(Ordering::SeqCst) != 0 {
            std::thread::yield_now();
        }
        frame_ms.push(frame.elapsed().as_secs_f64() * 1000.0);
        if (tick + 1) % 60 == 0 {
            // SAFETY: as above.
            hash = hash.wrapping_mul(31) ^ unsafe { arena_hash(arena.get()) };
        }
    }
    let cores = (processor_seconds() - cpu) / start.elapsed().as_secs_f64();
    let at = |v: &mut Vec<f64>, q: f64| {
        v.sort_by(f64::total_cmp);
        v[((v.len() - 1) as f64 * q) as usize]
    };
    println!(
        "{mode} threads={threads} gamework={gamework} step_median={:.2} step_p99={:.2} frame_median={:.2} frame_p99={:.2} cores={cores:.1} hash={hash:016x}",
        at(&mut step_ms, 0.5),
        at(&mut step_ms, 0.99),
        at(&mut frame_ms, 0.5),
        at(&mut frame_ms, 0.99),
    );
}
