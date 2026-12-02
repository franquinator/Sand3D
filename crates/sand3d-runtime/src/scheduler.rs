//! Disjoint checkerboard phases and the scheduler boundary.
//!
//! `ChunkScheduler` is the trait every backend implements: native threads,
//! the deterministic single-thread oracle and, in a later step, the WASM
//! coordinator. The contract is narrow on purpose: every chunk id passed in is
//! visited exactly once and a task may only write data owned by that chunk.
//!
//! The native backend lives in [`crate::native`]. It uses scoped system threads
//! and a single atomic work counter, so no `Mutex`/`RwLock` appears anywhere in
//! the dispatch path.

use sand3d_core::{CHUNK_COUNT, CHUNK_STRIDE_Y, CHUNK_STRIDE_Z, CHUNKS_PER_AXIS_X, ChunkScratch};

/// Disjoint simulation phase of the spatial checkerboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    Red,
    Black,
}

impl Phase {
    #[inline(always)]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Red => Self::Black,
            Self::Black => Self::Red,
        }
    }

    /// Returns the phase for a chunk id.
    #[inline(always)]
    pub const fn of_chunk(chunk: usize) -> Self {
        let cx = chunk % CHUNKS_PER_AXIS_X;
        let cy = (chunk / CHUNK_STRIDE_Y) % CHUNKS_PER_AXIS_X;
        let cz = chunk / CHUNK_STRIDE_Z;
        if (cx + cy + cz) & 1 == 0 {
            Self::Red
        } else {
            Self::Black
        }
    }

    #[inline(always)]
    pub const fn is_red(self) -> bool {
        matches!(self, Self::Red)
    }

    /// Phase order for a tick.
    ///
    /// Alternating the order every tick prevents the same phase from always
    /// winning adjacent-cell conflicts, which would introduce a directional
    /// bias in the automaton.
    #[inline]
    pub const fn order(tick: u64, alternate: bool) -> [Phase; 2] {
        if alternate && tick & 1 == 1 {
            [Phase::Black, Phase::Red]
        } else {
            [Phase::Red, Phase::Black]
        }
    }
}

/// Scheduler configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedulerConfig {
    pub worker_threads: usize,
    /// Alternate the phase order every tick to avoid directional bias.
    pub alternate_phase_order: bool,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        Self {
            worker_threads: workers,
            alternate_phase_order: true,
        }
    }
}

/// Executes a closure over the chunk ids of one checkerboard phase.
///
/// Implementations must guarantee that every chunk in `chunks` is visited
/// exactly once. Each invocation receives a scratch owned by the current
/// worker, so tasks never write to shared voxel memory. The returned scratches
/// are merged by the coordinator after the phase barrier.
pub trait ChunkScheduler {
    fn execute<F>(&mut self, phase: Phase, chunks: &[u32], task: F) -> Vec<ChunkScratch>
    where
        F: Fn(u32, &mut ChunkScratch) + Sync;
}

/// Reference implementation and determinism oracle.
///
/// It visits chunks in ascending order on the calling thread. Differential
/// tests compare the native backend against it.
#[derive(Clone, Copy, Debug, Default)]
pub struct SingleThreadScheduler;

impl ChunkScheduler for SingleThreadScheduler {
    fn execute<F>(&mut self, _phase: Phase, chunks: &[u32], task: F) -> Vec<ChunkScratch>
    where
        F: Fn(u32, &mut ChunkScratch) + Sync,
    {
        if chunks.is_empty() {
            return Vec::new();
        }
        let mut scratch = ChunkScratch::with_capacity(chunks.len() * 8);
        for &chunk in chunks {
            task(chunk, &mut scratch);
        }
        vec![scratch]
    }
}

/// Returns the chunk ids for one phase in ascending order.
pub fn chunks_for_phase(phase: Phase) -> Vec<u32> {
    (0..CHUNK_COUNT)
        .filter(|&chunk| Phase::of_chunk(chunk) == phase)
        .map(|chunk| chunk as u32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_are_disjoint_and_exhaustive() {
        let red = chunks_for_phase(Phase::Red);
        let black = chunks_for_phase(Phase::Black);
        assert_eq!(red.len(), CHUNK_COUNT / 2);
        assert_eq!(black.len(), CHUNK_COUNT / 2);
        assert!(
            red.iter()
                .all(|c| Phase::of_chunk(*c as usize) == Phase::Red)
        );
        assert!(
            black
                .iter()
                .all(|c| Phase::of_chunk(*c as usize) == Phase::Black)
        );
        let mut all = red;
        all.extend(black);
        all.sort_unstable();
        assert_eq!(all, (0..CHUNK_COUNT as u32).collect::<Vec<_>>());
    }

    #[test]
    fn phase_opposition() {
        assert_eq!(Phase::Red.opposite(), Phase::Black);
        assert_eq!(Phase::Black.opposite(), Phase::Red);
    }

    #[test]
    fn phase_order_alternates_on_odd_ticks() {
        assert_eq!(Phase::order(0, true), [Phase::Red, Phase::Black]);
        assert_eq!(Phase::order(1, true), [Phase::Black, Phase::Red]);
        assert_eq!(Phase::order(2, true), [Phase::Red, Phase::Black]);
        assert_eq!(Phase::order(1, false), [Phase::Red, Phase::Black]);
    }

    #[test]
    fn single_thread_visits_each_chunk_once() {
        use std::sync::atomic::{AtomicU32, Ordering};

        let chunks = chunks_for_phase(Phase::Red);
        let visits: Vec<AtomicU32> = (0..CHUNK_COUNT).map(|_| AtomicU32::new(0)).collect();
        let mut scheduler = SingleThreadScheduler;
        scheduler.execute(Phase::Red, &chunks, |chunk, _scratch| {
            visits[chunk as usize].fetch_add(1, Ordering::Relaxed);
        });
        for &chunk in &chunks {
            assert_eq!(visits[chunk as usize].load(Ordering::Relaxed), 1);
        }
        let total: u32 = visits
            .iter()
            .map(|count| count.load(Ordering::Relaxed))
            .sum();
        assert_eq!(total, CHUNK_COUNT as u32 / 2);
    }
}
