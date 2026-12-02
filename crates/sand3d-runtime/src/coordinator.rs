//! Platform-independent contract for the WASM worker coordinator.
//!
//! The browser build never shares voxel memory. The main thread acts as the
//! coordinator, partitions one checkerboard phase into isolated worker batches
//! and exchanges structured-clone messages (`postMessage`) with each worker.
//! This module owns the message shapes and the completion state machine; it has
//! no `web-sys`, `wasm-bindgen` or JavaScript dependency, so it compiles and is
//! tested on the host.
//!
//! # Message flow
//!
//! ```text
//! coordinator                      worker
//!      │  WorkerCommand::Run(batch)   │
//!      ├─────────────────────────────▶│  simulate owned chunks + halo
//!      │                              │
//!      │  WorkerEvent::Done{epoch}    │
//!      │◀─────────────────────────────┤
//!      │  when all workers reported:  │
//!      │  barrier, next phase         │
//! ```
//!
//! Each batch carries an `epoch`. Results for an older epoch are ignored, which
//! makes a late worker message harmless after a phase was cancelled. Voxel data
//! stays in each worker; only chunk ids and small halo tables travel in the
//! messages.

use crate::scheduler::{Phase, chunks_for_phase};

/// Work assigned to one isolated worker for one phase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkBatch {
    /// Stable worker slot, `0..worker_count`.
    pub worker: u32,
    /// Monotonic phase identifier. Echoed back in the completion event.
    pub epoch: u64,
    /// Phase the batch belongs to.
    pub phase: Phase,
    /// Chunk ids owned by this worker for the phase, in ascending order.
    pub chunks: Vec<u32>,
}

/// Message sent from the coordinator to a worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerCommand {
    /// Run one phase over the assigned chunks.
    Run(ChunkBatch),
    /// Release resources and stop the worker.
    Shutdown,
}

/// Message sent from a worker back to the coordinator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerEvent {
    /// The worker finished its batch. `visited` must equal the batch length.
    Done {
        worker: u32,
        epoch: u64,
        phase: Phase,
        visited: u32,
    },
    /// The worker aborted the batch. `code` is a small stable error code.
    Failed { worker: u32, epoch: u64, code: u16 },
}

/// Result of feeding one worker event to the coordinator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoordinatorStatus {
    /// More workers still have to report.
    Waiting,
    /// Every worker reported and the phase barrier can advance.
    PhaseComplete,
    /// The event belonged to a different epoch or phase and was ignored.
    Stale,
    /// The same worker reported twice for the current epoch.
    Duplicate,
    /// A worker failed; the epoch is aborted.
    WorkerFailed { worker: u32, code: u16 },
}

/// Main-thread state machine for the isolated-worker backend.
///
/// It does not own worker threads; the web layer drives it from JavaScript
/// message handlers or from the WASM event loop.
#[derive(Clone, Debug)]
pub struct WasmCoordinator {
    worker_count: usize,
    epoch: u64,
    phase: Option<Phase>,
    done: Vec<bool>,
    completed: usize,
    aborted: bool,
}

impl WasmCoordinator {
    /// Creates a coordinator for a fixed number of worker slots.
    ///
    /// `0` is clamped to `1` so the state machine always has somewhere to send
    /// work, matching [`crate::NativeScheduler`] semantics.
    pub fn new(worker_count: usize) -> Self {
        let worker_count = worker_count.max(1);
        Self {
            worker_count,
            epoch: 0,
            phase: None,
            done: vec![false; worker_count],
            completed: 0,
            aborted: false,
        }
    }

    /// Number of worker slots.
    #[inline]
    pub fn worker_count(&self) -> usize {
        self.worker_count
    }

    /// Epoch of the current (or most recent) phase.
    #[inline]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Phase currently in flight, if any.
    #[inline]
    pub fn phase(&self) -> Option<Phase> {
        self.phase
    }

    /// `true` when the current epoch was aborted by a worker failure.
    #[inline]
    pub fn is_aborted(&self) -> bool {
        self.aborted
    }

    /// Signs the start of a phase and returns one batch per worker slot.
    ///
    /// Chunk ids are split into contiguous slices of the ascending phase list
    /// so each worker owns a spatially coherent set. Slots with no chunks
    /// receive an empty batch and must still report `Done { visited: 0 }`.
    pub fn begin_phase(&mut self, phase: Phase) -> Vec<ChunkBatch> {
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.phase = Some(phase);
        self.done = vec![false; self.worker_count];
        self.completed = 0;
        self.aborted = false;

        partition(phase, self.worker_count, self.epoch)
    }

    /// Feeds one worker event into the state machine.
    pub fn on_event(&mut self, event: WorkerEvent) -> CoordinatorStatus {
        match event {
            WorkerEvent::Done {
                worker,
                epoch,
                phase,
                visited: _,
            } => {
                if !self.matches(worker, epoch, phase) {
                    return CoordinatorStatus::Stale;
                }
                if self.done[worker as usize] {
                    return CoordinatorStatus::Duplicate;
                }
                self.done[worker as usize] = true;
                self.completed += 1;
                if self.aborted {
                    return CoordinatorStatus::Stale;
                }
                if self.completed == self.worker_count {
                    CoordinatorStatus::PhaseComplete
                } else {
                    CoordinatorStatus::Waiting
                }
            }
            WorkerEvent::Failed {
                worker,
                epoch,
                code,
            } => {
                let phase = match self.phase {
                    Some(phase) => phase,
                    None => return CoordinatorStatus::Stale,
                };
                if !self.matches(worker, epoch, phase) {
                    return CoordinatorStatus::Stale;
                }
                self.aborted = true;
                CoordinatorStatus::WorkerFailed { worker, code }
            }
        }
    }

    fn matches(&self, worker: u32, epoch: u64, phase: Phase) -> bool {
        self.phase == Some(phase) && worker < self.worker_count as u32 && epoch == self.epoch
    }
}

/// Static partition used by [`WasmCoordinator::begin_phase`].
///
/// Every chunk of the phase appears exactly once across all batches.
pub fn partition(phase: Phase, worker_count: usize, epoch: u64) -> Vec<ChunkBatch> {
    let worker_count = worker_count.max(1);
    let chunks = chunks_for_phase(phase);
    let chunk_count = chunks.len();
    let base = chunk_count / worker_count;
    let remainder = chunk_count % worker_count;

    let mut batches = Vec::with_capacity(worker_count);
    let mut offset = 0;
    for worker in 0..worker_count {
        let take = base + usize::from(worker < remainder);
        let end = offset + take;
        batches.push(ChunkBatch {
            worker: worker as u32,
            epoch,
            phase,
            chunks: chunks[offset..end].to_vec(),
        });
        offset = end;
    }
    batches
}

#[cfg(test)]
mod tests {
    use super::*;
    use sand3d_core::CHUNK_COUNT;

    #[test]
    fn partition_covers_each_phase_chunk_once() {
        for phase in [Phase::Red, Phase::Black] {
            let batches = partition(phase, 8, 1);
            let mut collected: Vec<u32> = batches
                .iter()
                .flat_map(|batch| batch.chunks.iter().copied())
                .collect();
            collected.sort_unstable();
            assert_eq!(collected, chunks_for_phase(phase));
            assert_eq!(collected.len(), CHUNK_COUNT / 2);
        }
    }

    #[test]
    fn partition_balances_batches() {
        let batches = partition(Phase::Red, 8, 1);
        assert_eq!(batches.len(), 8);
        let min = batches.iter().map(|b| b.chunks.len()).min().unwrap();
        let max = batches.iter().map(|b| b.chunks.len()).max().unwrap();
        assert!(max - min <= 1);
    }

    #[test]
    fn coordinator_completes_after_every_worker_reports() {
        let mut coordinator = WasmCoordinator::new(4);
        let batches = coordinator.begin_phase(Phase::Red);
        assert_eq!(coordinator.epoch(), 1);

        for (index, batch) in batches.iter().enumerate() {
            let event = WorkerEvent::Done {
                worker: batch.worker,
                epoch: batch.epoch,
                phase: batch.phase,
                visited: batch.chunks.len() as u32,
            };
            let status = coordinator.on_event(event);
            if index + 1 == batches.len() {
                assert_eq!(status, CoordinatorStatus::PhaseComplete);
            } else {
                assert_eq!(status, CoordinatorStatus::Waiting);
            }
        }
    }

    #[test]
    fn stale_epoch_is_ignored() {
        let mut coordinator = WasmCoordinator::new(2);
        let _ = coordinator.begin_phase(Phase::Red);
        let stale = coordinator.on_event(WorkerEvent::Done {
            worker: 0,
            epoch: 99,
            phase: Phase::Red,
            visited: 0,
        });
        assert_eq!(stale, CoordinatorStatus::Stale);
    }

    #[test]
    fn duplicate_report_does_not_complete_early() {
        let mut coordinator = WasmCoordinator::new(2);
        let batches = coordinator.begin_phase(Phase::Red);

        let first = WorkerEvent::Done {
            worker: batches[0].worker,
            epoch: batches[0].epoch,
            phase: batches[0].phase,
            visited: batches[0].chunks.len() as u32,
        };
        assert_eq!(
            coordinator.on_event(first.clone()),
            CoordinatorStatus::Waiting
        );
        assert_eq!(coordinator.on_event(first), CoordinatorStatus::Duplicate);
    }

    #[test]
    fn worker_failure_aborts_the_epoch() {
        let mut coordinator = WasmCoordinator::new(2);
        let batches = coordinator.begin_phase(Phase::Black);
        let status = coordinator.on_event(WorkerEvent::Failed {
            worker: batches[1].worker,
            epoch: batches[1].epoch,
            code: 7,
        });
        assert_eq!(
            status,
            CoordinatorStatus::WorkerFailed { worker: 1, code: 7 }
        );
        assert!(coordinator.is_aborted());
    }

    #[test]
    fn begin_phase_resets_completion_state() {
        let mut coordinator = WasmCoordinator::new(2);
        let first = coordinator.begin_phase(Phase::Red);
        for batch in &first {
            coordinator.on_event(WorkerEvent::Done {
                worker: batch.worker,
                epoch: batch.epoch,
                phase: batch.phase,
                visited: 0,
            });
        }

        let second = coordinator.begin_phase(Phase::Black);
        assert_eq!(coordinator.epoch(), 2);
        assert!(second.iter().all(|batch| batch.epoch == 2));
        assert_eq!(
            coordinator.on_event(WorkerEvent::Done {
                worker: 0,
                epoch: 2,
                phase: Phase::Black,
                visited: 0,
            }),
            CoordinatorStatus::Waiting
        );
    }
}
