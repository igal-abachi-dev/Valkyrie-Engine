//! One thread pool for the whole engine. Results come back in the order the work was given,
//! whatever order it ran in.

use crate::Error;
use rayon::prelude::*;
use std::sync::OnceLock;

/// A fixed set of worker threads. The engine makes one, sized once at start; tests make their
/// own to compare thread counts.
///
/// Rules for the work given to it:
///
/// - **Never hold a lock across a call into the pool.** A worker that waits for its own jobs
///   runs other jobs meanwhile; one that takes the same lock then never returns.
/// - **Never block a worker** on a file, a socket or a channel. Those get threads of their own.
/// - **Keep jobs coarse,** such as a page of rows: handing over a tiny one costs more than
///   the work.
///
/// ```
/// use valkyrie_core::ThreadPool;
///
/// let pool = ThreadPool::new(4)?;
/// assert_eq!(pool.map(vec![1, 2, 3], |n| n * 10), [10, 20, 30]);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct ThreadPool {
    pool: rayon::ThreadPool,
}

static GLOBAL: OnceLock<ThreadPool> = OnceLock::new();

impl ThreadPool {
    /// `threads` workers, from 1 to 256.
    pub fn new(threads: usize) -> Result<Self, Error> {
        let fix = "choose from 1 to 256 threads";
        if !(1..=256).contains(&threads) {
            return Err(Error::new("core.bad_thread_count", format!("{threads} threads"), fix));
        }
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("valkyrie-{i}"))
            .build()
            .map_err(|e| Error::new("core.no_threads", e.to_string(), fix))?;
        Ok(ThreadPool { pool })
    }

    /// The engine's pool, one worker per logical processor. The first call sizes it.
    pub fn global() -> &'static ThreadPool {
        GLOBAL.get_or_init(|| {
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(256);
            ThreadPool::new(threads).expect("Windows starts one thread per processor")
        })
    }

    /// Sizes the engine's pool before first use. An error if it already has another size.
    pub fn init_global(threads: usize) -> Result<&'static ThreadPool, Error> {
        if GLOBAL.get().is_none() {
            // Losing a race here is caught by the size check below.
            let _ = GLOBAL.set(ThreadPool::new(threads)?);
        }
        let pool = ThreadPool::global();
        if pool.threads() != threads {
            return Err(Error::new(
                "core.pool_already_sized",
                format!("the engine's pool has {} threads, not {threads}", pool.threads()),
                "size the pool once, before anything uses it",
            ));
        }
        Ok(pool)
    }

    /// How many workers there are.
    pub fn threads(&self) -> usize {
        self.pool.current_num_threads()
    }

    /// Runs `work` on every item and returns the results in the order of the items.
    pub fn map<T: Send, R: Send>(&self, items: Vec<T>, work: impl Fn(T) -> R + Send + Sync) -> Vec<R> {
        self.pool.install(|| items.into_par_iter().map(work).collect())
    }

    /// Runs `work` on one of the pool's threads at some point; the caller does not wait. For
    /// tasks another library hands out, such as PhysX's, which it waits for itself.
    ///
    /// ```
    /// use std::sync::mpsc::channel;
    /// use valkyrie_core::ThreadPool;
    ///
    /// let pool = ThreadPool::new(2)?;
    /// let (send, receive) = channel();
    /// pool.spawn(move || send.send(7).unwrap());
    /// assert_eq!(receive.recv().unwrap(), 7);
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn spawn(&self, work: impl FnOnce() + Send + 'static) {
        self.pool.spawn(work);
    }

    /// When the calling thread is one of the pool's own, runs the pool's waiting work on it
    /// until `done` says yes, so that a wait inside the pool cannot starve it. From any other
    /// thread it returns at once: there the caller may simply block.
    ///
    /// ```
    /// use valkyrie_core::ThreadPool;
    ///
    /// ThreadPool::new(1)?.help_until(|| false); // not one of its threads
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn help_until(&self, mut done: impl FnMut() -> bool) {
        if self.pool.current_thread_index().is_none() {
            return;
        }
        while !done() {
            if self.pool.yield_now() != Some(rayon::Yield::Executed) {
                std::thread::yield_now();
            }
        }
    }

    /// Runs `work` on every item and returns when all are done.
    ///
    /// ```
    /// use valkyrie_core::ThreadPool;
    ///
    /// ThreadPool::new(2)?.for_each(vec![1, 2, 3], |_| {});
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn for_each<T: Send>(&self, items: Vec<T>, work: impl Fn(T) + Send + Sync) {
        self.pool.install(|| items.into_par_iter().for_each(work));
    }
}
