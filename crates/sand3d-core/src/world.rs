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
use crate::material::Material;
use crate::simulation::{ChunkScratch, MoveIntent, SimulationStats};
use crate::voxel::{FIELD_COUNT, VoxelBuffer};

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
    /// Movement intentions rejected by conflict resolution or occupancy.
    pub moves_blocked: u64,
}

/// Result of an internal resynchronisation pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ResyncStats {
    chunks: u32,
    bytes: u64,
}

/// Config-aware indexing. The canonical helpers in `index.rs` are fixed to
/// 128^3; this layout follows `WorldConfig` so small test worlds and future
/// regions can reuse the same `World`.
#[derive(Clone, Copy, Debug)]
struct WorldLayout {
    width: usize,
    height: usize,
    depth: usize,
    chunk_size: usize,
    chunks_x: usize,
    chunks_y: usize,
    chunk_stride_y: usize,
    chunk_stride_z: usize,
}

impl WorldLayout {
    fn new(config: &WorldConfig) -> Self {
        let width = config.size[0] as usize;
        let height = config.size[1] as usize;
        let depth = config.size[2] as usize;
        let chunk_size = config.chunk_size as usize;
        let chunks_x = width / chunk_size;
        let chunks_y = height / chunk_size;
        let chunk_stride_y = chunks_x;
        let chunk_stride_z = chunks_x * chunks_y;
        Self {
            width,
            height,
            depth,
            chunk_size,
            chunks_x,
            chunks_y,
            chunk_stride_y,
            chunk_stride_z,
        }
    }

    #[inline(always)]
    fn in_bounds(&self, x: usize, y: usize, z: usize) -> bool {
        x < self.width && y < self.height && z < self.depth
    }

    #[inline(always)]
    fn linear(&self, x: usize, y: usize, z: usize) -> usize {
        x + y * self.width + z * self.width * self.height
    }

    #[inline(always)]
    fn chunk_index(&self, cx: usize, cy: usize, cz: usize) -> usize {
        cx + cy * self.chunk_stride_y + cz * self.chunk_stride_z
    }

    #[inline(always)]
    fn chunk_index_at(&self, x: usize, y: usize, z: usize) -> usize {
        self.chunk_index(
            x / self.chunk_size,
            y / self.chunk_size,
            z / self.chunk_size,
        )
    }

    #[inline(always)]
    fn chunk_index_of_linear(&self, index: usize) -> usize {
        let x = index % self.width;
        let y = (index / self.width) % self.height;
        let z = index / (self.width * self.height);
        self.chunk_index_at(x, y, z)
    }

    #[inline(always)]
    fn chunk_coords(&self, chunk: usize) -> (usize, usize, usize) {
        let cx = chunk % self.chunks_x;
        let cy = (chunk / self.chunk_stride_y) % self.chunks_y;
        let cz = chunk / self.chunk_stride_z;
        (cx, cy, cz)
    }

    #[inline(always)]
    fn volume(&self) -> usize {
        self.width * self.height * self.depth
    }

    #[inline(always)]
    fn chunk_count(&self) -> usize {
        self.chunks_x * self.chunks_y * (self.depth / self.chunk_size)
    }

    #[inline(always)]
    fn chunk_payload_bytes(&self) -> usize {
        FIELD_COUNT * self.chunk_size * self.chunk_size * self.chunk_size
    }
}

/// Headless simulation world.
pub struct World {
    config: WorldConfig,
    layout: WorldLayout,
    front: VoxelBuffer,
    back: VoxelBuffer,
    chunk_meta: Vec<ChunkMeta>,
    front_id: u8,
    tick: u64,
    last_stats: TickStats,
    simulation: SimulationStats,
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
            chunk_meta,
            front_id: 0,
            tick: 0,
            last_stats: TickStats::default(),
            simulation: SimulationStats::default(),
        })
    }

    /// Creates a small demo scene: a wall floor, a wall perimeter and a sand
    /// block in the middle. The scene is deterministic for a given config.
    pub fn with_demo_scene(config: WorldConfig) -> Result<Self, WorldError> {
        let mut world = Self::new(config)?;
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
                copy_row(&mut resized.front, &self.front, dst_start, src_start, copy_w);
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

    /// Writes a voxel to both buffers and marks its chunk dirty.
    ///
    /// Returns `true` if the front buffer actually changed. Direct edits are
    /// meant for tick boundaries; during a tick, simulation code writes only to
    /// [`World::back_mut`].
    pub fn set(&mut self, x: usize, y: usize, z: usize, material: Material) -> bool {
        let Some(index) = self.linear_index(x, y, z) else {
            return false;
        };
        if self.front.material(index) == material {
            return false;
        }

        self.front.set_material(index, material);
        self.back.set_material(index, material);
        let chunk = self.layout.chunk_index_at(x, y, z);
        self.chunk_meta[chunk].mark_dirty();
        self.chunk_meta[chunk].mark_active();
        self.wake_neighbors_active(chunk);
        true
    }

    /// Counts voxels of one material in the front buffer.
    pub fn count_material(&self, material: Material) -> u64 {
        let value = material.as_u8();
        self.front
            .materials()
            .iter()
            .filter(|&&candidate| candidate == value)
            .count() as u64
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

    /// Appends movement intentions for one active chunk.
    ///
    /// The front buffer is the only source of truth; this method never writes
    /// to either buffer. Intentions go to the caller-owned [`ChunkScratch`], so
    /// several workers can call this concurrently through an immutable
    /// `&World`.
    pub fn simulate_chunk(&self, chunk: usize, scratch: &mut ChunkScratch) {
        if chunk >= self.layout.chunk_count() || !self.chunk_meta[chunk].is_active() {
            return;
        }

        let chunk_size = self.layout.chunk_size;
        let (cx, cy, cz) = self.layout.chunk_coords(chunk);
        let x0 = cx * chunk_size;
        let y0 = cy * chunk_size;
        let z0 = cz * chunk_size;
        let rotation = (self.tick as usize) & 3;

        for local_z in 0..chunk_size {
            let z = z0 + local_z;
            for local_y in 0..chunk_size {
                let y = y0 + local_y;
                for local_x in 0..chunk_size {
                    let x = x0 + local_x;
                    let index = self.layout.linear(x, y, z);
                    if self.front.material(index) != Material::Sand {
                        continue;
                    }
                    if y > 0 {
                        let below = index - self.layout.width;
                        if self.front.material(below) == Material::Empty {
                            scratch.push(index, below, Material::Sand);
                            continue;
                        }
                    }
                    if let Some(target) = self.diagonal_target(x, y, z, rotation) {
                        scratch.push(index, target, Material::Sand);
                    }
                }
            }
        }

        scratch.record_simulated_chunk(chunk as u32);
    }

    /// Merges worker scratches, resolves destination conflicts and applies the
    /// winning moves to the back buffer.
    ///
    /// Intentions are sorted by `(target, source)`, so the result does not
    /// depend on which worker produced them. The lowest source index wins a
    /// contested target. A winner is also skipped if the target is already
    /// occupied in the back buffer, which happens when the previous
    /// checkerboard phase moved sand there.
    pub fn apply_moves(&mut self, scratches: &[ChunkScratch]) -> SimulationStats {
        let mut stats = SimulationStats::default();
        for scratch in scratches {
            stats.simulated_chunks += scratch.simulated_chunks();
            stats.moves_proposed += scratch.move_count() as u64;
        }

        let mut moves: Vec<MoveIntent> = Vec::with_capacity(stats.moves_proposed as usize);
        for scratch in scratches {
            moves.extend_from_slice(scratch.moves());
        }

        if !moves.is_empty() {
            moves.sort_unstable_by_key(|intent| (intent.target, intent.source));

            let mut cursor = 0;
            while cursor < moves.len() {
                let target = moves[cursor].target;
                let winner = moves[cursor];
                cursor += 1;

                // Every other intention for the same target loses.
                while cursor < moves.len() && moves[cursor].target == target {
                    stats.moves_blocked += 1;
                    cursor += 1;
                }

                let target_index = target as usize;
                if self.back.material(target_index) != Material::Empty {
                    stats.moves_blocked += 1;
                    continue;
                }

                let source_index = winner.source as usize;
                if self.front.material(source_index) != winner.material {
                    stats.moves_blocked += 1;
                    continue;
                }

                self.back.set_material(source_index, Material::Empty);
                self.back.set_material(target_index, winner.material);

                let source_chunk = self.layout.chunk_index_of_linear(source_index);
                let target_chunk = self.layout.chunk_index_of_linear(target_index);
                self.chunk_meta[source_chunk].mark_dirty();
                self.chunk_meta[target_chunk].mark_dirty();
                stats.moves_applied += 1;
            }
        }

        // Hybrid activation: touched-by-move => active; neighbor of touched => recheck
        // movable sand in back (fixes freezing). Simulated, not touched, not near touched => sleep.
        let chunk_count = self.layout.chunk_count();
        let mut touched_flag = vec![false; chunk_count];
        for intent in &moves {
            let s = self.layout.chunk_index_of_linear(intent.source as usize);
            let t = self.layout.chunk_index_of_linear(intent.target as usize);
            touched_flag[s] = true;
            touched_flag[t] = true;
        }
        let mut near_touched = vec![false; chunk_count];
        let max_x = self.layout.chunks_x - 1;
        let max_y = self.layout.chunks_y - 1;
        let max_z = (self.layout.depth / self.layout.chunk_size) - 1;
        for c in 0..chunk_count {
            if !touched_flag[c] { continue; }
            near_touched[c] = true;
            let (cx, cy, cz) = self.layout.chunk_coords(c);
            if cx > 0 { near_touched[self.layout.chunk_index(cx - 1, cy, cz)] = true; }
            if cx < max_x { near_touched[self.layout.chunk_index(cx + 1, cy, cz)] = true; }
            if cy > 0 { near_touched[self.layout.chunk_index(cx, cy - 1, cz)] = true; }
            if cy < max_y { near_touched[self.layout.chunk_index(cx, cy + 1, cz)] = true; }
            if cz > 0 { near_touched[self.layout.chunk_index(cx, cy, cz - 1)] = true; }
            if cz < max_z { near_touched[self.layout.chunk_index(cx, cy, cz + 1)] = true; }
        }

        let mut rescan: Vec<u32> = Vec::new();
        for scratch in scratches {
            rescan.extend_from_slice(scratch.simulated_chunk_ids());
        }
        // Add touched chunks and their neighbors (near_touched already computed).
        for c in 0..chunk_count {
            if near_touched[c] { rescan.push(c as u32); }
        }
        rescan.sort_unstable();
        rescan.dedup();

        for &chunk_u32 in &rescan {
            let chunk = chunk_u32 as usize;
            if touched_flag[chunk] {
                self.chunk_meta[chunk].mark_active();
            } else if near_touched[chunk] {
                if self.chunk_has_movable_sand(&self.back, chunk) {
                    self.chunk_meta[chunk].mark_active();
                } else {
                    self.chunk_meta[chunk].clear_active();
                }
            } else {
                // simulated, no moves, no touched neighbor => safe to sleep
                self.chunk_meta[chunk].clear_active();
            }
        }

        self.simulation.add(stats);
        stats
    }

    /// Recomputes every active flag from the front buffer.
    ///
    /// Normal edits maintain the flag incrementally. This scan is for loaded
    /// worlds, tooling and diagnostics; it visits the whole volume.
    pub fn refresh_active_flags(&mut self) {
        for chunk in 0..self.layout.chunk_count() {
            if self.chunk_has_movable_sand(&self.front, chunk) {
                self.chunk_meta[chunk].mark_active();
            } else {
                self.chunk_meta[chunk].clear_active();
            }
        }
    }

    fn diagonal_target(&self, x: usize, y: usize, z: usize, rotation: usize) -> Option<usize> {
        if y == 0 {
            return None;
        }
        const DIRECTIONS: [[isize; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];
        let target_y = y - 1;
        for step in 0..4 {
            let [dx, dz] = DIRECTIONS[(step + rotation) & 3];
            let nx = x as isize + dx;
            let nz = z as isize + dz;
            if nx < 0 || nz < 0 {
                continue;
            }
            let (nx, nz) = (nx as usize, nz as usize);
            if nx >= self.layout.width || nz >= self.layout.depth {
                continue;
            }
            let target = self.layout.linear(nx, target_y, nz);
            if self.front.material(target) == Material::Empty {
                return Some(target);
            }
        }
        None
    }

    fn chunk_has_movable_sand(&self, buffer: &VoxelBuffer, chunk: usize) -> bool {
        let chunk_size = self.layout.chunk_size;
        let (cx, cy, cz) = self.layout.chunk_coords(chunk);
        let x0 = cx * chunk_size;
        let y0 = cy * chunk_size;
        let z0 = cz * chunk_size;
        let sand = Material::Sand.as_u8();
        let mats = buffer.materials();
        for local_z in 0..chunk_size {
            let z = z0 + local_z;
            for local_y in 0..chunk_size {
                let y = y0 + local_y;
                let row_start = self.layout.linear(x0, y, z);
                for local_x in 0..chunk_size {
                    let idx = row_start + local_x;
                    if mats[idx] != sand {
                        continue;
                    }
                    if y > 0 {
                        let below = idx - self.layout.width;
                        if mats[below] == 0 {
                            return true;
                        }
                        let x = x0 + local_x;
                        // Any diagonal-down empty means potentially movable.
                        const DIRS: [[isize; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];
                        for [dx, dz] in DIRS {
                            let nx = x as isize + dx;
                            let nz = z as isize + dz;
                            if nx < 0
                                || nz < 0
                                || nx >= self.layout.width as isize
                                || nz >= self.layout.depth as isize
                            {
                                continue;
                            }
                            let tidx = self.layout.linear(nx as usize, y - 1, nz as usize);
                            if mats[tidx] == 0 {
                                return true;
                            }
                        }
                    }
                }
            }
        }
        false
    }

    fn wake_neighbors_active(&self, chunk: usize) {
        let (cx, cy, cz) = self.layout.chunk_coords(chunk);
        let max_x = self.layout.chunks_x - 1;
        let max_y = self.layout.chunks_y - 1;
        let max_z = (self.layout.depth / self.layout.chunk_size) - 1;
        let wake = |x: usize, y: usize, z: usize| {
            self.chunk_meta[self.layout.chunk_index(x, y, z)].mark_active();
        };
        if cx > 0 {
            wake(cx - 1, cy, cz);
        }
        if cx < max_x {
            wake(cx + 1, cy, cz);
        }
        if cy > 0 {
            wake(cx, cy - 1, cz);
        }
        if cy < max_y {
            wake(cx, cy + 1, cz);
        }
        if cz > 0 {
            wake(cx, cy, cz - 1);
        }
        if cz < max_z {
            wake(cx, cy, cz + 1);
        }
    }

    /// Applies one command. Returns the number of voxels written.
    ///
    /// `Pause` and `Resume` do not edit the world; the runtime consumes them.
    pub fn apply_command(&mut self, command: &WorldCommand) -> u64 {
        match command {
            WorldCommand::SetVoxel { x, y, z, material } => {
                u64::from(self.set(*x as usize, *y as usize, *z as usize, *material))
            }
            WorldCommand::Brush {
                center,
                radius,
                material,
            } => self.brush(*center, *radius, *material),
            WorldCommand::Clear => self.clear(),
            WorldCommand::Pause | WorldCommand::Resume => 0,
        }
    }

    /// Applies a batch of commands in order.
    ///
    /// Returns `(commands that changed data, voxels written)`.
    pub fn apply_commands(&mut self, commands: &[WorldCommand]) -> (u32, u64) {
        let mut applied = 0;
        let mut written = 0;
        for command in commands {
            let changed = self.apply_command(command);
            if changed > 0 {
                applied += 1;
                written += changed;
            }
        }
        (applied, written)
    }

    /// Empties the world and clears chunk metadata.
    ///
    /// Returns the number of voxels that were not empty. Because both buffers
    /// are cleared together, no resynchronisation is required.
    pub fn clear(&mut self) -> u64 {
        let changed = self.volume() as u64 - self.count_material(Material::Empty);
        self.front.clear();
        self.back.clear();
        for meta in &self.chunk_meta {
            meta.clear_dirty();
            meta.clear_active();
            meta.bump_generation();
        }
        changed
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
    /// [`World::mark_chunk_dirty`]. Phase 3 will replace this hook with the
    /// chunk scheduler.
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

    /// Copies every dirty chunk from `front` to `back` and clears dirty flags.
    fn resync_dirty(&mut self) -> ResyncStats {
        let mut chunks = 0;
        let mut bytes: u64 = 0;
        for chunk in 0..self.chunk_meta.len() {
            if !self.chunk_meta[chunk].is_dirty() {
                continue;
            }
            copy_chunk(&self.front, &mut self.back, &self.layout, chunk);
            self.chunk_meta[chunk].clear_dirty();
            chunks += 1;
            bytes += self.layout.chunk_payload_bytes() as u64;
        }
        ResyncStats { chunks, bytes }
    }

    fn clear_all_dirty(&mut self) {
        for meta in &self.chunk_meta {
            meta.clear_dirty();
        }
    }

    fn brush(&mut self, center: [i32; 3], radius: u32, material: Material) -> u64 {
        let max_dim = self
            .layout
            .width
            .max(self.layout.height)
            .max(self.layout.depth) as i64;
        let radius = (radius as i64).min(max_dim);
        let radius_sq = radius * radius;

        let lo = [
            (center[0] as i64 - radius).max(0) as usize,
            (center[1] as i64 - radius).max(0) as usize,
            (center[2] as i64 - radius).max(0) as usize,
        ];
        let hi = [
            ((center[0] as i64 + radius + 1).min(self.layout.width as i64)).max(0) as usize,
            ((center[1] as i64 + radius + 1).min(self.layout.height as i64)).max(0) as usize,
            ((center[2] as i64 + radius + 1).min(self.layout.depth as i64)).max(0) as usize,
        ];

        let mut written = 0;
        for z in lo[2]..hi[2] {
            for y in lo[1]..hi[1] {
                for x in lo[0]..hi[0] {
                    let dx = x as i64 - center[0] as i64;
                    let dy = y as i64 - center[1] as i64;
                    let dz = z as i64 - center[2] as i64;
                    if dx * dx + dy * dy + dz * dz <= radius_sq && self.set(x, y, z, material) {
                        written += 1;
                    }
                }
            }
        }
        written
    }
}

/// Copies one row (a contiguous run along X) between two buffers.
fn copy_row(dst: &mut VoxelBuffer, src: &VoxelBuffer, dst_start: usize, src_start: usize, len: usize) {
    let dst_end = dst_start + len;
    let src_end = src_start + len;
    dst.material[dst_start..dst_end].copy_from_slice(&src.material[src_start..src_end]);
    dst.velocity_x[dst_start..dst_end].copy_from_slice(&src.velocity_x[src_start..src_end]);
    dst.velocity_y[dst_start..dst_end].copy_from_slice(&src.velocity_y[src_start..src_end]);
    dst.velocity_z[dst_start..dst_end].copy_from_slice(&src.velocity_z[src_start..src_end]);
    dst.flags[dst_start..dst_end].copy_from_slice(&src.flags[src_start..src_end]);
    dst.auxiliary[dst_start..dst_end].copy_from_slice(&src.auxiliary[src_start..src_end]);
}

/// Copies one chunk between buffers using row-sized slices.
///
/// The canonical `x + y * W + z * W * H` layout means a chunk is not contiguous
/// in memory, but each 8-voxel row along X is. Copying row by row keeps the
/// selective resync reasonably tight.
fn copy_chunk(src: &VoxelBuffer, dst: &mut VoxelBuffer, layout: &WorldLayout, chunk: usize) {
    let (cx, cy, cz) = layout.chunk_coords(chunk);
    let chunk_size = layout.chunk_size;
    let x0 = cx * chunk_size;
    let y0 = cy * chunk_size;
    let z0 = cz * chunk_size;

    macro_rules! copy_field {
        ($field:ident, $start:expr, $end:expr) => {
            dst.$field[$start..$end].copy_from_slice(&src.$field[$start..$end]);
        };
    }

    for local_z in 0..chunk_size {
        for local_y in 0..chunk_size {
            let start = layout.linear(x0, y0 + local_y, z0 + local_z);
            let end = start + chunk_size;
            copy_field!(material, start, end);
            copy_field!(velocity_x, start, end);
            copy_field!(velocity_y, start, end);
            copy_field!(velocity_z, start, end);
            copy_field!(flags, start, end);
            copy_field!(auxiliary, start, end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small_config() -> WorldConfig {
        WorldConfig::new([16, 16, 16], 8)
    }

    fn small_world() -> World {
        World::new(small_config()).expect("small world must be valid")
    }

    #[test]
    fn new_world_is_empty_and_metadata_is_sized() {
        let world = small_world();
        assert_eq!(world.volume(), 16 * 16 * 16);
        assert_eq!(world.chunk_count(), 8);
        assert_eq!(world.chunk_size(), 8);
        assert_eq!(world.front_buffer(), 0);
        assert_eq!(world.tick_count(), 0);
        assert_eq!(world.count_material(Material::Empty), world.volume() as u64);
        assert_eq!(world.buffer_bytes(), world.volume() * FIELD_COUNT);
        assert_eq!(world.chunk_payload_bytes(), 6 * 8 * 8 * 8);
        for chunk in 0..world.chunk_count() {
            let meta = world.chunk_meta(chunk).unwrap();
            assert!(!meta.is_dirty());
            assert!(!meta.is_active());
        }
    }

    #[test]
    fn out_of_bounds_reads_and_writes_are_safe() {
        let mut world = small_world();
        assert_eq!(world.get(16, 0, 0), Material::Empty);
        assert_eq!(world.get_checked(0, 16, 0), None);
        assert_eq!(world.get_checked(0, 0, 16), None);
        assert_eq!(world.linear_index(16, 0, 0), None);
        assert_eq!(world.chunk_of(16, 0, 0), None);
        assert!(!world.set(16, 0, 0, Material::Sand));
        assert!(!world.set(0, 0, 16, Material::Sand));
        assert_eq!(world.count_material(Material::Sand), 0);
    }

    #[test]
    fn set_writes_both_buffers_and_marks_dirty() {
        let mut world = small_world();
        assert!(world.set(3, 4, 5, Material::Sand));
        // Repeating the same write is a no-op.
        assert!(!world.set(3, 4, 5, Material::Sand));

        assert_eq!(world.get(3, 4, 5), Material::Sand);
        let index = world.linear_index(3, 4, 5).unwrap();
        assert_eq!(world.back().material(index), Material::Sand);

        let chunk = world.chunk_of(3, 4, 5).unwrap();
        assert!(world.chunk_meta(chunk).unwrap().is_dirty());
        assert!(world.chunk_meta(chunk).unwrap().is_active());
        assert_eq!(world.dirty_chunk_count(), 1);
        assert!(world.active_chunk_count() >= 1);
    }

    #[test]
    fn resize_preserves_overlapping_region() {
        let mut world = small_world();
        world.set(1, 2, 3, Material::Sand);
        world.set(14, 14, 14, Material::Wall);

        let grown = world
            .resized_preserving(WorldConfig::new([24, 16, 16], 8))
            .expect("grown world must be valid");
        assert_eq!(grown.config().size, [24, 16, 16]);
        assert_eq!(grown.get(1, 2, 3), Material::Sand);
        assert_eq!(grown.get(14, 14, 14), Material::Wall);
        assert_eq!(grown.count_material(Material::Sand), 1);
        assert_eq!(grown.count_material(Material::Wall), 1);
        assert!(grown.active_chunk_count() > 0);

        let shrunk = world
            .resized_preserving(WorldConfig::new([8, 8, 8], 8))
            .expect("shrunk world must be valid");
        assert_eq!(shrunk.config().size, [8, 8, 8]);
        assert_eq!(shrunk.get(1, 2, 3), Material::Sand);
        assert_eq!(shrunk.get(14, 14, 14), Material::Empty);
        assert_eq!(shrunk.count_material(Material::Sand), 1);
        assert_eq!(shrunk.count_material(Material::Wall), 0);
    }

    #[test]
    fn swap_swaps_buffer_handles_not_contents() {
        let mut world = small_world();
        let front_ptr = world.front.material.as_ptr();
        let back_ptr = world.back.material.as_ptr();

        world.swap_buffers();

        assert_eq!(world.front.material.as_ptr(), back_ptr);
        assert_eq!(world.back.material.as_ptr(), front_ptr);
        assert_eq!(world.front_buffer(), 1);
        assert_eq!(world.volume(), 16 * 16 * 16);
    }

    #[test]
    fn resync_copies_only_dirty_chunks() {
        let mut world = small_world();
        // Chunks 0 and 1 along X are dirtied by these writes.
        world.set(1, 1, 1, Material::Sand);
        world.set(9, 1, 1, Material::Wall);
        assert_eq!(world.dirty_chunk_count(), 2);

        // Corrupt the back buffer of a dirty chunk and of a clean chunk.
        let dirty_index = world.linear_index(1, 1, 1).unwrap();
        let clean_index = world.linear_index(1, 1, 9).unwrap();
        world.back.set_material(dirty_index, Material::Empty);
        world.back.set_material(clean_index, Material::Wall);

        let resync = world.resync_dirty();
        assert_eq!(resync.chunks, 2);
        assert_eq!(resync.bytes, 2 * world.chunk_payload_bytes() as u64);

        // Dirty chunk was restored from the front buffer.
        assert_eq!(world.back.material(dirty_index), Material::Sand);
        // Clean chunk was intentionally not touched.
        assert_eq!(world.back.material(clean_index), Material::Wall);
        assert_eq!(world.dirty_chunk_count(), 0);
    }

    #[test]
    fn brush_writes_a_sphere() {
        let mut world = small_world();
        let written = world.apply_command(&WorldCommand::Brush {
            center: [8, 8, 8],
            radius: 1,
            material: Material::Sand,
        });
        // A radius-1 sphere is the centre plus its six face neighbours.
        assert_eq!(written, 7);
        assert_eq!(world.count_material(Material::Sand), 7);
        assert_eq!(world.get(8, 8, 8), Material::Sand);
        assert_eq!(world.get(9, 8, 8), Material::Sand);
        assert_eq!(world.get(10, 8, 8), Material::Empty);
    }

    #[test]
    fn brush_radius_zero_writes_one_voxel_and_clips_at_borders() {
        let mut world = small_world();
        assert_eq!(
            world.apply_command(&WorldCommand::Brush {
                center: [0, 0, 0],
                radius: 0,
                material: Material::Wall,
            }),
            1
        );
        assert_eq!(world.get(0, 0, 0), Material::Wall);
        assert_eq!(world.count_material(Material::Wall), 1);
    }

    #[test]
    fn clear_command_empties_world_and_flags() {
        let mut world = World::with_demo_scene(small_config()).unwrap();
        let sand_before = world.count_material(Material::Sand);
        let wall_before = world.count_material(Material::Wall);
        assert!(sand_before > 0);
        assert!(wall_before > 0);

        let changed = world.apply_command(&WorldCommand::Clear);
        assert_eq!(changed, sand_before + wall_before);
        assert_eq!(world.count_material(Material::Empty), world.volume() as u64);
        assert_eq!(world.dirty_chunk_count(), 0);
        assert_eq!(world.active_chunk_count(), 0);

        // Both buffers are empty, so the next tick needs no resync.
        let stats = world.tick(&[]);
        assert_eq!(stats.resynced_chunks, 0);
    }

    #[test]
    fn demo_scene_mass_is_conserved_across_ticks() {
        let mut world = World::with_demo_scene(small_config()).unwrap();
        let sand_before = world.count_material(Material::Sand);
        let wall_before = world.count_material(Material::Wall);
        assert!(sand_before > 0);

        for _ in 0..120 {
            let stats = world.tick(&[]);
            assert_eq!(stats.changed_voxels, 0);
            assert_eq!(stats.dirty_chunks, 0);
            assert_eq!(stats.resynced_chunks, 0);
        }

        assert_eq!(world.count_material(Material::Sand), sand_before);
        assert_eq!(world.count_material(Material::Wall), wall_before);
        assert_eq!(world.tick_count(), 120);
    }

    #[test]
    fn double_buffers_match_after_demo_ticks() {
        let mut world = World::with_demo_scene(small_config()).unwrap();
        for _ in 0..8 {
            world.tick(&[]);
        }
        for index in 0..world.volume() {
            assert_eq!(
                world.front().materials()[index],
                world.back().materials()[index],
                "front/back mismatch at {index}"
            );
        }
    }

    #[test]
    fn simulated_back_buffer_write_is_committed_and_resynced() {
        let mut world = small_world();
        assert!(world.set(4, 4, 4, Material::Sand));

        let source = world.linear_index(4, 4, 4).unwrap();
        let target = world.linear_index(4, 3, 4).unwrap();
        let source_chunk = world.chunk_of(4, 4, 4).unwrap();

        // Simulate one falling step inside the tick hook.
        let stats = world.tick_with(&[], |world| {
            world.back_mut().set_material(source, Material::Empty);
            world.back_mut().set_material(target, Material::Sand);
            world.mark_chunk_dirty(source_chunk);
        });

        assert_eq!(stats.dirty_chunks, 1);
        assert_eq!(world.get(4, 4, 4), Material::Empty);
        assert_eq!(world.get(4, 3, 4), Material::Sand);
        assert_eq!(world.count_material(Material::Sand), 1);

        // The next tick resynchronises the chunk from front to back.
        let stats = world.tick(&[]);
        assert_eq!(stats.resynced_chunks, 1);
        assert_eq!(stats.resynced_bytes, world.chunk_payload_bytes() as u64);
        assert_eq!(world.back().material(target), Material::Sand);
        assert_eq!(world.count_material(Material::Sand), 1);
    }

    #[test]
    fn dirty_chunks_are_reported_then_cleared_at_next_tick_start() {
        let mut world = small_world();
        let edits = [
            WorldCommand::SetVoxel {
                x: 0,
                y: 0,
                z: 0,
                material: Material::Wall,
            },
            WorldCommand::SetVoxel {
                x: 8,
                y: 0,
                z: 0,
                material: Material::Wall,
            },
        ];

        let stats = world.tick(&edits);
        assert_eq!(stats.dirty_chunks, 2, "renderer sees this tick's changes");
        assert_eq!(stats.resynced_chunks, 0, "first tick has nothing to resync");
        assert_eq!(world.dirty_chunk_count(), 2);

        let stats = world.tick(&[]);
        assert_eq!(stats.resynced_chunks, 2, "previous changes were resynced");
        assert_eq!(stats.dirty_chunks, 0);
        assert_eq!(world.dirty_chunk_count(), 0);
    }

    #[test]
    fn default_world_matches_canonical_layout() {
        let world = World::new(WorldConfig::DEFAULT).unwrap();
        assert_eq!(world.volume(), crate::config::WORLD_VOLUME);
        assert_eq!(world.chunk_count(), crate::config::CHUNK_COUNT);
        assert_eq!(world.buffer_bytes(), crate::layout::BUFFER_BYTES);
        assert_eq!(
            core::mem::size_of::<ChunkMeta>(),
            crate::layout::CHUNK_META_STRIDE
        );
    }

    #[test]
    fn world_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<World>();
    }

    fn run_automaton_tick(world: &mut World, reverse: bool) {
        world.tick_with(&[], |world| {
            for parity in [0u8, 1] {
                let mut chunks = world.chunks_for_parity(parity);
                if reverse {
                    chunks.reverse();
                }
                let mut scratch = ChunkScratch::new();
                for chunk in chunks {
                    world.simulate_chunk(chunk as usize, &mut scratch);
                }
                world.apply_moves(&[scratch]);
            }
        });
    }

    #[test]
    fn sand_falls_one_voxel_per_tick() {
        let mut world = small_world();
        assert!(world.set(2, 4, 2, Material::Sand));

        run_automaton_tick(&mut world, false);
        assert_eq!(world.get(2, 4, 2), Material::Empty);
        assert_eq!(world.get(2, 3, 2), Material::Sand);
        assert_eq!(world.count_material(Material::Sand), 1);

        run_automaton_tick(&mut world, false);
        assert_eq!(world.get(2, 2, 2), Material::Sand);
    }

    #[test]
    fn sand_rests_on_a_wall_floor_without_disappearing() {
        let mut world = small_world();
        for z in 0..16 {
            for x in 0..16 {
                world.set(x, 0, z, Material::Wall);
            }
        }
        for y in 1..=6 {
            world.set(5, y, 5, Material::Sand);
        }

        for _ in 0..32 {
            run_automaton_tick(&mut world, false);
        }

        assert_eq!(world.count_material(Material::Sand), 6);
        assert_eq!(world.get(5, 1, 5), Material::Sand);
    }

    #[test]
    fn conflicting_diagonals_choose_the_lowest_source() {
        let mut world = small_world();
        // Both sources fall diagonally into (2, 4, 2); the cells below them
        // are blocked so the horizontal preference matters.
        assert!(world.set(1, 4, 2, Material::Wall));
        assert!(world.set(3, 4, 2, Material::Wall));
        assert!(world.set(4, 4, 2, Material::Wall));
        assert!(world.set(1, 5, 2, Material::Sand));
        assert!(world.set(3, 5, 2, Material::Sand));

        run_automaton_tick(&mut world, false);

        assert_eq!(world.count_material(Material::Sand), 2);
        assert_eq!(world.get(2, 4, 2), Material::Sand);
        assert_eq!(world.get(1, 5, 2), Material::Empty, "lowest index wins");
        assert_eq!(world.get(3, 5, 2), Material::Sand);
    }

    #[test]
    fn diagonal_move_crosses_a_chunk_boundary() {
        let mut world = small_world();
        // Source in chunk 0 at x = 7, target in the next chunk at x = 8.
        assert!(world.set(7, 0, 1, Material::Wall));
        assert!(world.set(7, 1, 1, Material::Sand));

        let source_chunk = world.chunk_of(7, 1, 1).unwrap();
        let target_chunk = world.chunk_of(8, 0, 1).unwrap();
        assert_ne!(source_chunk, target_chunk);

        run_automaton_tick(&mut world, false);

        assert_eq!(world.get(7, 1, 1), Material::Empty);
        assert_eq!(world.get(8, 0, 1), Material::Sand);
        assert!(world.chunk_meta(source_chunk).unwrap().is_dirty());
        assert!(world.chunk_meta(target_chunk).unwrap().is_dirty());
        // Sand rests on floor: chunk should sleep.
        assert!(!world.chunk_meta(target_chunk).unwrap().is_active());
    }

    #[test]
    fn merge_order_does_not_change_the_result() {
        fn run(reverse: bool) -> u64 {
            let mut world = small_world();
            for z in 0..16 {
                for x in 0..16 {
                    world.set(x, 0, z, Material::Wall);
                }
            }
            for y in 1..=4 {
                for z in 5..11 {
                    for x in 5..11 {
                        world.set(x, y, z, Material::Sand);
                    }
                }
            }
            for _ in 0..16 {
                run_automaton_tick(&mut world, reverse);
            }
            world.content_hash()
        }

        assert_eq!(run(false), run(true));
    }

    #[test]
    fn stale_active_chunks_are_cleared_after_scanning() {
        let mut world = small_world();
        assert!(world.set(1, 1, 1, Material::Sand));
        assert!(world.is_chunk_active(0));

        // Directly remove the sand from both buffers without clearing the flag.
        let index = world.linear_index(1, 1, 1).unwrap();
        world.front.set_material(index, Material::Empty);
        world.back.set_material(index, Material::Empty);
        assert!(world.is_chunk_active(0));

        run_automaton_tick(&mut world, false);
        assert!(!world.is_chunk_active(0));
    }
}
