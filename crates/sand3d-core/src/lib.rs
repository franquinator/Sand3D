//! Platform-independent simulation core for Sand3D.
//!
//! This crate owns the world configuration, material identifiers, linear SoA
//! addressing, the canonical memory layout constants and the headless `World`.
//! It has no graphics, windowing, thread or WASM dependencies.

pub mod chunk;
pub mod command;
pub mod config;
pub mod index;
pub mod layout;
pub mod material;
pub mod raycast;
pub mod simulation;
pub mod voxel;
pub mod world;

pub use chunk::{CHUNK_ACTIVE, CHUNK_DIRTY, ChunkMeta};
pub use command::WorldCommand;
pub use config::*;
pub use index::*;
pub use layout::*;
pub use material::*;
pub use raycast::{RaycastHit, raycast};
pub use simulation::{ChunkScratch, MoveIntent, SimulationStats};
pub use voxel::{FIELD_COUNT, VoxelBuffer};
pub use world::{TickStats, World, WorldError};
