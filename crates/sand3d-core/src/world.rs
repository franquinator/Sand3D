//! Headless world storage and the double-buffer lifecycle.
//!
//! # Double buffering
//!
//! The world owns two `VoxelBuffer`s, `front` and `back`. The invariant is:
//!
//! > At the start of every tick, `back` mirrors `front` for every chunk.
//!
//! A tick proceeds as follows:
//!
//! 1. Resynchronise the chunks marked dirty by the previous tick (`front` to
//!    `back`), clearing their dirty flags.
//! 2. Apply queued commands. Edits are written to both buffers so the
//!    invariant is preserved even if a chunk is not simulated.
//! 3. Run the simulation hook. Simulation code reads `front` and writes only
//!    to `back`, marking every chunk it touches as dirty.
//! 4. Swap `front` and `back` with `std::mem::swap`. This swaps `Vec` handles,
//!    not the 12 MiB payload.
//!
//! After the swap, the new `front` holds the completed tick and the dirty set
//! identifies exactly the chunks the renderer must remesh. At the next tick
//! boundary those chunks are copied from `front` to `back` to restore the
//! invariant. The cost of that copy is proportional to the chunks that changed,
//! not to the whole arena.

use crate::chunk::ChunkMeta;
use crate::command::WorldCommand;
use crate::config::{WorldConfig, WorldConfigError};
use crate::material::{Material, MaterialRegistry};
use crate::simulation::SimulationStats;
use crate::voxel::{FIELD_COUNT, VoxelBuffer};

mod automaton;
mod edit;
mod grid;
mod materials;
mod sync;
#[cfg(test)]
mod tests;

use self::grid::WorldLayout;
use self::sync::copy_row;

/// Errors returned while constructing a world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldError {
    /// The supplied configuration is not a valid chunk-aligned world.
    InvalidConfig(WorldConfigError),
    /// The buffer allocation does not fit in `usize` on this platform.
    AllocationOverflow,
}

impl core::fmt::Display for WorldError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidConfig(err) => write!(f, "invalid world configuration: {err}"),
            Self::AllocationOverflow => f.write_str("world allocation overflows usize"),
        }
    }
}

impl std::error::Error for WorldError {}

impl From<WorldConfigError> for WorldError {
    fn from(value: WorldConfigError) -> Self {
        Self::InvalidConfig(value)
    }
}

/// Counters describing one completed tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickStats {
    /// Tick number after the tick completed (1 for the first tick).
    pub tick: u64,
    /// Number of commands that actually changed voxel data.
    pub commands_applied: u32,
    /// Number of voxel writes produced by commands.
    pub changed_voxels: u64,
    /// Chunks changed during this tick; the renderer must remesh them.
    pub dirty_chunks: u32,
    /// Chunks that currently contain falling material.
    pub active_chunks: u32,
    /// Chunks copied from `front` to `back` at the start of the tick.
    pub resynced_chunks: u32,
    /// Bytes copied while resynchronising.
    pub resynced_bytes: u64,
    /// Active chunks scanned by the sand automaton.
    pub simulated_chunks: u32,
    /// Movement intentions generated before conflict resolution.
    pub moves_proposed: u64,
    /// Movement intentions applied to the back buffer.
    pub moves_applied: u64,
    /// Applied movements that swapped two materials by density.
    pub moves_displaced: u64,
    /// Movement intentions rejected by conflict resolution or occupancy.
    pub moves_blocked: u64,
}

/// Result of an internal resynchronisation pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ResyncStats {
    chunks: u32,
    bytes: u64,
}

/// Headless simulation world.
pub struct World {
    config: WorldConfig,
    layout: WorldLayout,
    front: VoxelBuffer,
    back: VoxelBuffer,
    materials: MaterialRegistry,
    chunk_meta: Vec<ChunkMeta>,
    front_id: u8,
    tick: u64,
    last_stats: TickStats,
    simulation: SimulationStats,
    rng_state: u64,
}

impl World {
    /// Creates an empty world. Both buffers start identical and clean.
    pub fn new(config: WorldConfig) -> Result<Self, WorldError> {
        config.validate()?;

        let layout = WorldLayout::new(&config);
        let volume = layout.volume();
        // Two buffers of six bytes per voxel.
        if volume.checked_mul(FIELD_COUNT * 2).is_none() {
            return Err(WorldError::AllocationOverflow);
        }

        let chunk_count = layout.chunk_count();
        let chunk_meta = (0..chunk_count).map(|_| ChunkMeta::new()).collect();

        Ok(Self {
            config,
            layout,
            front: VoxelBuffer::zeroed(volume),
            back: VoxelBuffer::zeroed(volume),
            materials: MaterialRegistry::new(),
            chunk_meta,
            front_id: 0,
            tick: 0,
            last_stats: TickStats::default(),
            simulation: SimulationStats::default(),
            rng_state: 0x9E37_79B9_7F4A_7C15 ^ (volume as u64),
        })
    }

    /// Creates a small demo scene: a wall floor, a wall perimeter and a sand
    /// block in the middle. The scene is deterministic for a given config.
    pub fn with_demo_scene(config: WorldConfig) -> Result<Self, WorldError> {
        Self::with_demo_scene_and_materials(config, MaterialRegistry::new())
    }

    /// Creates the demo scene using an existing material registry.
    ///
    /// Used by the runtime to rebuild the demo without losing user-defined
    /// materials.
    pub fn with_demo_scene_and_materials(
        config: WorldConfig,
        materials: MaterialRegistry,
    ) -> Result<Self, WorldError> {
        let mut world = Self::new(config)?;
        world.materials = materials;
        let [width, height, depth] = [world.layout.width, world.layout.height, world.layout.depth];

        for z in 0..depth {
            for x in 0..width {
                world.set(x, 0, z, Material::Wall);
            }
        }

        if height > 1 {
            for y in 1..height {
                for x in 0..width {
                    world.set(x, y, 0, Material::Wall);
                    world.set(x, y, depth - 1, Material::Wall);
                }
                for z in 0..depth {
                    world.set(0, y, z, Material::Wall);
                    world.set(width - 1, y, z, Material::Wall);
                }
            }
        }

        let x0 = width / 4;
        let x1 = (3 * width / 4).max(x0 + 1).min(width);
        let z0 = depth / 4;
        let z1 = (3 * depth / 4).max(z0 + 1).min(depth);
        let y0 = 1;
        let y1 = (height / 3).max(y0 + 1).min(height);
        for z in z0..z1 {
            for y in y0..y1 {
                for x in x0..x1 {
                    world.set(x, y, z, Material::Sand);
                }
            }
        }

        // Both buffers received the same edits, so nothing needs resyncing.
        world.clear_all_dirty();
        Ok(world)
    }

    /// Creates a new world with `config`, copying the overlapping voxel region.
    ///
    /// The returned world owns fresh buffers: only the intersection of the old
    /// and new dimensions is copied, and voxels outside the new bounds are
    /// discarded. Copied chunks are marked active so the scheduler rescans
    /// them; the renderer detects the configuration change and rebuilds its
    /// chunk cache. The tick counter is preserved.
    pub fn resized_preserving(&self, config: WorldConfig) -> Result<Self, WorldError> {
        let mut resized = Self::new(config)?;
        let copy_w = self.layout.width.min(resized.layout.width);
        let copy_h = self.layout.height.min(resized.layout.height);
        let copy_d = self.layout.depth.min(resized.layout.depth);

        for z in 0..copy_d {
            for y in 0..copy_h {
                let src_start = self.layout.linear(0, y, z);
                let dst_start = resized.layout.linear(0, y, z);
                copy_row(
                    &mut resized.front,
                    &self.front,
                    dst_start,
                    src_start,
                    copy_w,
                );
                copy_row(&mut resized.back, &self.back, dst_start, src_start, copy_w);
            }
        }

        let chunk_size = resized.layout.chunk_size;
        let copied = [
            copy_w / chunk_size,
            copy_h / chunk_size,
            copy_d / chunk_size,
        ];
        for cz in 0..copied[2] {
            for cy in 0..copied[1] {
                for cx in 0..copied[0] {
                    let chunk = resized.layout.chunk_index(cx, cy, cz);
                    resized.chunk_meta[chunk].mark_active();
                }
            }
        }

        resized.materials = self.materials.clone();
        resized.tick = self.tick;
        Ok(resized)
    }

    /// World configuration.
    #[inline]
    pub fn config(&self) -> WorldConfig {
        self.config
    }

    /// Number of voxels in the world.
    #[inline]
    pub fn volume(&self) -> usize {
        self.layout.volume()
    }

    /// Number of simulation chunks.
    #[inline]
    pub fn chunk_count(&self) -> usize {
        self.layout.chunk_count()
    }

    /// Edge length of a simulation chunk.
    #[inline]
    pub fn chunk_size(&self) -> usize {
        self.layout.chunk_size
    }

    /// Bytes in one complete front or back buffer.
    #[inline]
    pub fn buffer_bytes(&self) -> usize {
        self.volume() * FIELD_COUNT
    }

    /// Bytes copied when a single chunk is resynchronised.
    #[inline]
    pub fn chunk_payload_bytes(&self) -> usize {
        self.layout.chunk_payload_bytes()
    }

    /// Index of the buffer currently exposed as `front` (0 or 1).
    #[inline]
    pub fn front_buffer(&self) -> u8 {
        self.front_id
    }

    /// Number of completed ticks.
    #[inline]
    pub fn tick_count(&self) -> u64 {
        self.tick
    }

    /// Counters from the last completed tick.
    #[inline]
    pub fn last_stats(&self) -> TickStats {
        self.last_stats
    }

    /// Read-only view of the front buffer.
    #[inline]
    pub fn front(&self) -> &VoxelBuffer {
        &self.front
    }

    /// Read-only view of the back buffer.
    #[inline]
    pub fn back(&self) -> &VoxelBuffer {
        &self.back
    }

    /// Mutable view of the back buffer.
    ///
    /// Simulation code may write here while a tick is in progress. Callers must
    /// mark every touched chunk dirty with [`World::mark_chunk_dirty`]. Editing
    /// the front buffer directly is not supported.
    #[inline]
    pub fn back_mut(&mut self) -> &mut VoxelBuffer {
        &mut self.back
    }

    /// Linear index for in-bounds coordinates, or `None` outside the world.
    #[inline]
    pub fn linear_index(&self, x: usize, y: usize, z: usize) -> Option<usize> {
        if self.layout.in_bounds(x, y, z) {
            Some(self.layout.linear(x, y, z))
        } else {
            None
        }
    }

    /// Chunk id for in-bounds coordinates, or `None` outside the world.
    #[inline]
    pub fn chunk_of(&self, x: usize, y: usize, z: usize) -> Option<usize> {
        if self.layout.in_bounds(x, y, z) {
            Some(self.layout.chunk_index_at(x, y, z))
        } else {
            None
        }
    }

    /// Chunk coordinates `(cx, cy, cz)` for a chunk id, or `None` if the id is
    /// outside this world.
    #[inline]
    pub fn chunk_coords(&self, chunk: usize) -> Option<(usize, usize, usize)> {
        if chunk >= self.layout.chunk_count() {
            return None;
        }
        Some(self.layout.chunk_coords(chunk))
    }

    /// Checkerboard colour of a chunk: `(cx + cy + cz) & 1`.
    ///
    /// `0` is the red phase and `1` is the black phase, matching
    /// `sand3d_runtime::Phase` without making the core depend on the runtime.
    #[inline]
    pub fn chunk_parity(&self, chunk: usize) -> Option<u8> {
        let (cx, cy, cz) = self.chunk_coords(chunk)?;
        Some(((cx + cy + cz) & 1) as u8)
    }

    /// Returns the chunk ids of one checkerboard colour in ascending order.
    ///
    /// This is the config-aware equivalent of `runtime::chunks_for_phase`; it
    /// works for the default 128^3 world and for small test worlds.
    pub fn chunks_for_parity(&self, parity: u8) -> Vec<u32> {
        let parity = parity & 1;
        (0..self.layout.chunk_count())
            .filter(|&chunk| {
                let (cx, cy, cz) = self.layout.chunk_coords(chunk);
                ((cx + cy + cz) & 1) as u8 == parity
            })
            .map(|chunk| chunk as u32)
            .collect()
    }

    /// `true` if the chunk is currently flagged as containing falling material.
    #[inline]
    pub fn is_chunk_active(&self, chunk: usize) -> bool {
        self.chunk_meta.get(chunk).is_some_and(ChunkMeta::is_active)
    }

    /// Reads a voxel. Out-of-bounds coordinates return `Material::Empty`.
    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> Material {
        self.get_checked(x, y, z).unwrap_or(Material::Empty)
    }

    /// Reads a voxel, returning `None` outside the world.
    #[inline]
    pub fn get_checked(&self, x: usize, y: usize, z: usize) -> Option<Material> {
        let index = self.linear_index(x, y, z)?;
        Some(self.front.material(index))
    }

    /// Stable hash of the visible world state.
    ///
    /// The hash covers every front-buffer field and the tick counter, so two
    /// runs that produce the same state always compare equal. It is used by the
    /// determinism tests; it is not a cryptographic hash.
    pub fn content_hash(&self) -> u64 {
        let mut hash = self.front.content_hash();
        hash ^= self.tick.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        hash
    }

    /// Runs one tick without simulation.
    #[inline]
    pub fn tick(&mut self, commands: &[WorldCommand]) -> TickStats {
        self.tick_with(commands, |_world| {})
    }

    /// Runs one tick, invoking `simulate` after commands are applied and before
    /// the swap.
    ///
    /// The closure receives the world so it can read [`World::front`] and write
    /// [`World::back_mut`]. It must mark every chunk it modifies with
    /// [`World::mark_chunk_dirty`]; the runtime connects its checkerboard
    /// scheduler through this hook.
    pub fn tick_with<F>(&mut self, commands: &[WorldCommand], simulate: F) -> TickStats
    where
        F: FnOnce(&mut Self),
    {
        let resync = self.resync_dirty();
        let (commands_applied, changed_voxels) = self.apply_commands(commands);

        self.simulation = SimulationStats::default();
        simulate(self);

        self.swap_buffers();

        let simulation = self.simulation;
        let stats = TickStats {
            tick: self.tick + 1,
            commands_applied,
            changed_voxels,
            dirty_chunks: self.dirty_chunk_count(),
            active_chunks: self.active_chunk_count(),
            resynced_chunks: resync.chunks,
            resynced_bytes: resync.bytes,
            simulated_chunks: simulation.simulated_chunks,
            moves_proposed: simulation.moves_proposed,
            moves_applied: simulation.moves_applied,
            moves_displaced: simulation.moves_displaced,
            moves_blocked: simulation.moves_blocked,
        };
        self.tick += 1;
        self.last_stats = stats;
        stats
    }

    /// Swaps front and back. O(1): only the `Vec` handles move.
    #[inline]
    pub fn swap_buffers(&mut self) {
        std::mem::swap(&mut self.front, &mut self.back);
        self.front_id ^= 1;
    }

    /// Number of chunks currently marked dirty.
    pub fn dirty_chunk_count(&self) -> u32 {
        self.chunk_meta
            .iter()
            .filter(|meta| meta.is_dirty())
            .count() as u32
    }

    /// Number of chunks currently marked active.
    pub fn active_chunk_count(&self) -> u32 {
        self.chunk_meta
            .iter()
            .filter(|meta| meta.is_active())
            .count() as u32
    }

    /// Iterates the chunks marked dirty in the last completed tick.
    pub fn dirty_chunks(&self) -> impl Iterator<Item = u32> + '_ {
        self.chunk_meta
            .iter()
            .enumerate()
            .filter(|(_, meta)| meta.is_dirty())
            .map(|(chunk, _)| chunk as u32)
    }

    /// Metadata for one chunk.
    #[inline]
    pub fn chunk_meta(&self, chunk: usize) -> Option<&ChunkMeta> {
        self.chunk_meta.get(chunk)
    }

    /// Marks a chunk dirty. Simulation code calls this for every chunk it
    /// writes into the back buffer.
    #[inline]
    pub fn mark_chunk_dirty(&mut self, chunk: usize) {
        if let Some(meta) = self.chunk_meta.get(chunk) {
            meta.mark_dirty();
        }
    }

    /// Marks a chunk as containing falling material.
    #[inline]
    pub fn mark_chunk_active(&mut self, chunk: usize) {
        if let Some(meta) = self.chunk_meta.get(chunk) {
            meta.mark_active();
        }
    }

    /// Clears the active flag of a chunk.
    #[inline]
    pub fn clear_chunk_active(&mut self, chunk: usize) {
        if let Some(meta) = self.chunk_meta.get(chunk) {
            meta.clear_active();
        }
    }
}
