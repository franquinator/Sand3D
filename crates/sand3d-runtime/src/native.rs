//! Native checkerboard scheduler built on scoped system threads.
//!
//! Each phase call spawns at most `worker_threads` scoped threads. They pull
//! work from a single `AtomicUsize` cursor, so load balancing is automatic and
//! no lock or channel is needed. Scoped threads borrow `task`, `chunks` and the
//! cursor directly, which avoids `Arc`, `'static` bounds and unsafe pointer
//! trickery.
//!
//! Spawning threads per phase keeps the implementation simple and safe. It is
//! the first native backend, not the final one: a persistent pool can replace
//! the internals without changing [`ChunkScheduler`]. See ADR-019.

use std::sync::atomic::{AtomicUsize, Ordering};

use sand3d_core::ChunkScratch;

use crate::scheduler::{ChunkScheduler, Phase, SchedulerConfig};

/// Native backend that runs one phase across scoped system threads.
#[derive(Clone, Copy, Debug)]
pub struct NativeScheduler {
    worker_threads: usize,
}

impl NativeScheduler {
    /// Creates a scheduler with the given worker count.
    ///
    /// `0` and `1` behave like a single-thread scheduler.
    pub fn new(worker_threads: usize) -> Self {
        Self {
            worker_threads: worker_threads.max(1),
        }
    }

    /// Creates a scheduler from a configuration.
    pub fn from_config(config: SchedulerConfig) -> Self {
        Self::new(config.worker_threads)
    }

    /// Number of workers requested at construction.
    #[inline]
    pub fn worker_threads(&self) -> usize {
        self.worker_threads
    }
}

impl Default for NativeScheduler {
    fn default() -> Self {
        Self::from_config(SchedulerConfig::default())
    }
}

impl ChunkScheduler for NativeScheduler {
    fn execute<F>(&mut self, _phase: Phase, chunks: &[u32], task: F) -> Vec<ChunkScratch>
    where
        F: Fn(u32, &mut ChunkScratch) + Sync,
    {
        if chunks.is_empty() {
            return Vec::new();
        }

        let workers = self.worker_threads.min(chunks.len()).max(1);
        let per_worker = chunks.len().div_ceil(workers).max(1);
        let mut scratches: Vec<ChunkScratch> = (0..workers)
            .map(|_| ChunkScratch::with_capacity(per_worker * 8))
            .collect();

        if workers == 1 {
            let scratch = &mut scratches[0];
            for &chunk in chunks {
                task(chunk, scratch);
            }
            return scratches;
        }

        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for scratch in scratches.iter_mut() {
                let next = &next;
                let task = &task;
                scope.spawn(move || {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&chunk) = chunks.get(index) else {
                            break;
                        };
                        task(chunk, scratch);
                    }
                });
            }
        });
        scratches
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::{SingleThreadScheduler, chunks_for_phase};
    use std::sync::atomic::{AtomicU32, Ordering};

    fn visit_counts(scheduler: &mut impl ChunkScheduler, phase: Phase, chunks: &[u32]) -> Vec<u32> {
        let visits: Vec<AtomicU32> = (0..sand3d_core::CHUNK_COUNT)
            .map(|_| AtomicU32::new(0))
            .collect();
        scheduler.execute(phase, chunks, |chunk, _scratch| {
            visits[chunk as usize].fetch_add(1, Ordering::Relaxed);
        });
        visits
            .iter()
            .map(|count| count.load(Ordering::Relaxed))
            .collect()
    }

    #[test]
    fn native_visits_every_chunk_exactly_once() {
        let chunks = chunks_for_phase(Phase::Red);
        let mut scheduler = NativeScheduler::new(4);
        let counts = visit_counts(&mut scheduler, Phase::Red, &chunks);
        for &chunk in &chunks {
            assert_eq!(counts[chunk as usize], 1, "chunk {chunk}");
        }
        let total: u32 = counts.iter().sum();
        assert_eq!(total, chunks.len() as u32);
    }

    #[test]
    fn native_matches_single_thread_visits() {
        let chunks = chunks_for_phase(Phase::Black);
        let mut single = SingleThreadScheduler;
        let mut native = NativeScheduler::new(8);
        let expected = visit_counts(&mut single, Phase::Black, &chunks);
        let actual = visit_counts(&mut native, Phase::Black, &chunks);
        assert_eq!(actual, expected);
    }

    #[test]
    fn empty_phase_is_a_no_op() {
        use std::sync::atomic::AtomicBool;

        let mut scheduler = NativeScheduler::new(4);
        let visited = AtomicBool::new(false);
        scheduler.execute(Phase::Red, &[], |_, _| {
            visited.store(true, Ordering::Relaxed);
        });
        assert!(!visited.load(Ordering::Relaxed));
    }

    #[test]
    fn zero_workers_clamps_to_one() {
        let scheduler = NativeScheduler::new(0);
        assert_eq!(scheduler.worker_threads(), 1);
    }

    #[test]
    fn worker_count_is_capped_by_chunk_count() {
        let mut scheduler = NativeScheduler::new(64);
        let chunks = [7, 9];
        let visits: Vec<AtomicU32> = (0..sand3d_core::CHUNK_COUNT)
            .map(|_| AtomicU32::new(0))
            .collect();
        scheduler.execute(Phase::Red, &chunks, |chunk, _scratch| {
            visits[chunk as usize].fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(visits[7].load(Ordering::Relaxed), 1);
        assert_eq!(visits[9].load(Ordering::Relaxed), 1);
    }
}
