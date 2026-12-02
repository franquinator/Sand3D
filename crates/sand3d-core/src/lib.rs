//! Platform-independent simulation core for Sand3D.
//!
//! This crate owns the world configuration, material identifiers, linear SoA
//! addressing and the canonical memory layout constants. It has no graphics,
//! windowing, thread or WASM dependencies.

pub mod config;
pub mod index;
pub mod layout;
pub mod material;

pub use config::*;
pub use index::*;
pub use layout::*;
pub use material::*;
