//! Runtime scheduling and the command boundary between the game and the
//! simulation.
//!
//! The command vocabulary lives in `sand3d-core` so `World` can apply edits
//! headless; this crate owns the FIFO queue, the tick orchestration, the
//! checkerboard scheduler and the WASM coordinator contract.
//!
//! Phase 3 adds two backends:
//!
//! - [`NativeScheduler`]: scoped system threads on Windows and other native
//!   targets.
//! - [`WasmCoordinator`]: the main-thread state machine for isolated Web
//!   Workers. Actual `postMessage` wiring lives in `sand3d-web`.

pub mod command;
pub mod coordinator;
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
pub mod runtime;
pub mod scheduler;
pub mod snapshot;

pub use command::{CommandQueue, WorldCommand};
pub use coordinator::{ChunkBatch, CoordinatorStatus, WasmCoordinator, WorkerCommand, WorkerEvent};
#[cfg(not(target_arch = "wasm32"))]
pub use native::NativeScheduler;
pub use runtime::SandRuntime;
pub use scheduler::{
    ChunkScheduler, Phase, SchedulerConfig, SingleThreadScheduler, chunks_for_phase,
};
pub use snapshot::FrameSnapshot;
