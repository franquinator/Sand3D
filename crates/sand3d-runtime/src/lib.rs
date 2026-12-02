//! Runtime scheduling and the command boundary between the game and the
//! simulation.
//!
//! The command vocabulary lives in `sand3d-core` so `World` can apply edits
//! headless; this crate owns the FIFO queue, the tick orchestration and the
//! scheduler trait. Native work-stealing and WASM worker backends are added in
//! Phase 3 behind the same `ChunkScheduler` trait.

pub mod command;
pub mod runtime;
pub mod scheduler;
pub mod snapshot;

pub use command::{CommandQueue, WorldCommand};
pub use runtime::SandRuntime;
pub use scheduler::{ChunkScheduler, Phase, SchedulerConfig, SingleThreadScheduler};
pub use snapshot::FrameSnapshot;
