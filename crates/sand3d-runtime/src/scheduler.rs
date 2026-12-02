use sand3d_core::{CHUNK_COUNT, CHUNK_STRIDE_Y, CHUNK_STRIDE_Z, CHUNKS_PER_AXIS_X};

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
/// exactly once. The closure may write only to the data owned by that chunk.
pub trait ChunkScheduler {
    fn execute<F>(&mut self, phase: Phase, chunks: &[u32], task: F)
    where
        F: Fn(u32) + Sync;
}

/// Reference implementation used before the threaded backends land.
///
/// It is deliberately simple and deterministic. It is also the oracle used by
/// differential tests against the native and WASM schedulers.
#[derive(Clone, Copy, Debug, Default)]
pub struct SingleThreadScheduler;

impl ChunkScheduler for SingleThreadScheduler {
    fn execute<F>(&mut self, _phase: Phase, chunks: &[u32], task: F)
    where
        F: Fn(u32) + Sync,
    {
        for &chunk in chunks {
            task(chunk);
        }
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
    fn single_thread_visits_each_chunk_once() {
        use std::sync::atomic::{AtomicU32, Ordering};

        let chunks = chunks_for_phase(Phase::Red);
        let visits: Vec<AtomicU32> = (0..CHUNK_COUNT).map(|_| AtomicU32::new(0)).collect();
        let mut scheduler = SingleThreadScheduler;
        scheduler.execute(Phase::Red, &chunks, |chunk| {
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
