//! Runtime scheduling and the command boundary between the game and the
//! simulation.
//!
//! Phase 1 provides the stable interfaces and a single-thread implementation.
//! Native work-stealing and WASM worker backends are added in Phase 3 behind
//! the same `ChunkScheduler` trait.

pub mod command;
pub mod scheduler;
pub mod snapshot;

pub use command::{CommandQueue, WorldCommand};
pub use scheduler::{ChunkScheduler, Phase, SchedulerConfig, SingleThreadScheduler};
pub use snapshot::FrameSnapshot;
