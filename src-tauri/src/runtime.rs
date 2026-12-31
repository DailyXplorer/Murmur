//! The async runtime Tauri runs commands and tasks on.
//!
//! Tokio's default is one worker per core (14 on an M4 Pro, 14 idle threads
//! with their stacks). Murmur's async work is network waits, timers and short
//! hops: the CPU-heavy parts (transcription, audio, hashing, archives) run on
//! their own threads, on `spawn_blocking`, which has a separate pool that this
//! cap does not touch, or in `blocking`, which frees the worker first. No non-test code blocks a worker on `block_on`.
//! Four workers keep the small machines as responsive as before (the default
//! on a 4-core machine) while saving the rest.

use std::sync::OnceLock;

const WORKERS: usize = 4;

static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

fn build(workers: usize) -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .thread_name("murmur-async")
        .enable_all()
        .build()
}

/// Hands Tauri a runtime with a capped worker count. Must run before anything
/// touches `tauri::async_runtime`; on failure Tauri keeps its default runtime.
pub fn install() {
    match build(WORKERS) {
        Ok(runtime) => {
            let handle = RUNTIME.get_or_init(|| runtime).handle().clone();
            tauri::async_runtime::set(handle);
        }
        Err(error) => eprintln!("Could not build the capped async runtime: {error}"),
    }
}

/// Runs work that keeps the thread busy or waiting, called from a task. The
/// worker hands its other tasks to another thread first, so an audio encode of
/// half a second does not hold back a dictation that ends meanwhile. Unlike
/// `spawn_blocking`, `work` can borrow: ten minutes of audio are not copied.
pub fn blocking<T>(work: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};

    match Handle::try_current().map(|handle| handle.runtime_flavor()) {
        Ok(RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        // The runtime of a test, or no runtime at all.
        _ => work(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The only worker waits in `blocking` for a task it had still to run.
    #[test]
    fn blocking_work_leaves_its_worker_to_the_other_tasks() {
        let runtime = build(1).unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let waited = runtime.block_on(async move {
            tokio::spawn(async move {
                tokio::spawn(async move { sender.send(7).unwrap() });
                blocking(|| receiver.recv_timeout(std::time::Duration::from_secs(10)))
            })
            .await
            .unwrap()
        });
        assert_eq!(waited, Ok(7));
    }

    #[test]
    fn blocking_work_also_runs_without_other_workers() {
        assert_eq!(blocking(|| 7), 7);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        assert_eq!(runtime.block_on(async { blocking(|| 7) }), 7);
        // A blocking thread that drives a task of its own.
        let runtime = build(1).unwrap();
        let handle = runtime.handle().clone();
        let nested = runtime.spawn_blocking(move || handle.block_on(async { blocking(|| 7) }));
        assert_eq!(runtime.block_on(nested).unwrap(), 7);
    }

    #[test]
    fn the_runtime_has_the_capped_workers_and_runs_blocking_work_beside_them() {
        let runtime = build(WORKERS).unwrap();
        assert_eq!(runtime.metrics().num_workers(), WORKERS);
        // Every worker stays busy; a blocking task still completes.
        let done = runtime.block_on(async {
            let busy: Vec<_> = (0..WORKERS)
                .map(|_| {
                    tokio::spawn(async {
                        std::thread::sleep(std::time::Duration::from_millis(150))
                    })
                })
                .collect();
            let blocking = tokio::task::spawn_blocking(|| 7);
            let value = blocking.await.unwrap();
            for task in busy {
                task.await.unwrap();
            }
            value
        });
        assert_eq!(done, 7);
    }
}
