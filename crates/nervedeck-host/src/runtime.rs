//! The engine's threads for async work (downloads, a phone's event, a window's request). Each local server
//! has its own (`service_runtime` in lib.rs).

use std::future::Future;
use std::sync::LazyLock;

use tokio::runtime::{Handle, Runtime};
use tokio::task::JoinHandle;

/// Tokio's default is one worker per CPU thread; the work here is light, and what blocks hands its worker
/// over (`blocking` in lib.rs), so a few are enough.
const WORKERS: usize = 4;

/// Lives as long as the process.
static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    let workers = std::thread::available_parallelism().map_or(WORKERS, |n| n.get().min(WORKERS));
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .thread_name("nervedeck-async")
        .enable_all()
        .build()
        .expect("the OS gives the app its threads")
});

pub fn handle() -> &'static Handle {
    RUNTIME.handle()
}

pub fn spawn<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> JoinHandle<T> {
    handle().spawn(work)
}

pub fn spawn_blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> JoinHandle<T> {
    handle().spawn_blocking(work)
}

/// Wait for `work` on a plain thread. Not from async code.
pub fn block_on<T>(work: impl Future<Output = T>) -> T {
    handle().block_on(work)
}
