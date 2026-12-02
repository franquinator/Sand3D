//! Canonical memory layout for the SoA arena.
//!
//! All offsets are byte offsets from the start of a 64-byte-aligned arena.
//! Sizes are derived from the default 128^3 world. The layout is intentionally
//! explicit: the allocator, the renderer and the tests must agree on these
//! numbers.

use crate::config::{CHUNK_COUNT, CHUNK_SIZE, WORLD_VOLUME};

/// Number of bytes per voxel in a single buffer (material + 3 velocities +
/// flags + auxiliary data).
pub const BYTES_PER_VOXEL: usize = 6;

/// Size of one complete grid buffer (front or back): 12 MiB.
pub const BUFFER_BYTES: usize = WORLD_VOLUME * BYTES_PER_VOXEL;

/// Front buffer begins at offset 0.
pub const FRONT_OFFSET: usize = 0;
/// Back buffer begins immediately after the front buffer.
pub const BACK_OFFSET: usize = FRONT_OFFSET + BUFFER_BYTES;

/// Static per-voxel colour (`u32` RGBA8) used by the renderer.
pub const STATIC_COLOR_OFFSET: usize = BACK_OFFSET + BUFFER_BYTES;
/// Static colour size: 8 MiB.
pub const STATIC_COLOR_BYTES: usize = WORLD_VOLUME * core::mem::size_of::<u32>();

/// Per-chunk metadata. Each entry is padded to a full cache line to avoid
/// false sharing between chunks processed by different threads.
pub const CHUNK_META_STRIDE: usize = 64;
/// Total metadata bytes: 4096 * 64 B = 256 KiB.
pub const CHUNK_META_BYTES: usize = CHUNK_COUNT * CHUNK_META_STRIDE;
/// Chunk metadata begins after the static colour array.
pub const CHUNK_META_OFFSET: usize = STATIC_COLOR_OFFSET + STATIC_COLOR_BYTES;

/// Entry in an outbox: target linear voxel index (`u32`) and source linear
/// voxel index (`u32`).
pub const OUTBOX_ENTRY_BYTES: usize = 8;

/// Maximum number of cross-chunk intents a single chunk can emit.
///
/// The outbox is segmented by the 26 neighbours:
/// - 6 faces * 64 cells = 384
/// - 12 edges * 8 cells = 96
/// - 8 corners * 1 cell = 8
/// - total = 488 entries
pub const OUTBOX_ENTRIES_PER_CHUNK: usize = 488;

/// 26 neighbour counters, `u16` each.
pub const OUTBOX_COUNTERS_PER_CHUNK: usize = 26 * core::mem::size_of::<u16>();

/// Unpadded outbox bytes per chunk.
pub const OUTBOX_UNPADDED_STRIDE: usize =
    OUTBOX_ENTRIES_PER_CHUNK * OUTBOX_ENTRY_BYTES + OUTBOX_COUNTERS_PER_CHUNK;

/// Outbox stride padded to 64 bytes so adjacent chunks do not share a cache
/// line.
pub const OUTBOX_STRIDE: usize = align_up(OUTBOX_UNPADDED_STRIDE, 64);

/// Outboxes begin after chunk metadata.
pub const OUTBOX_OFFSET: usize = CHUNK_META_OFFSET + CHUNK_META_BYTES;

/// Total outbox bytes: 4096 * 3968 B = ~15.5 MiB.
pub const OUTBOX_BYTES: usize = CHUNK_COUNT * OUTBOX_STRIDE;

/// Total arena footprint, rounded up to 64 bytes.
pub const ARENA_BYTES: usize = align_up(OUTBOX_OFFSET + OUTBOX_BYTES, 64);

/// Reserve 64 MiB in WASM to avoid `memory.grow` during play.
pub const ARENA_RESERVE_BYTES: usize = 64 * 1024 * 1024;

/// `const fn` alignment helper, usable in constant context.
#[inline(always)]
pub const fn align_up(value: usize, align: usize) -> usize {
    (value + align - 1) & !(align - 1)
}

/// Byte offsets of each array inside one grid buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferLayout {
    pub material: usize,
    pub velocity_x: usize,
    pub velocity_y: usize,
    pub velocity_z: usize,
    pub flags: usize,
    pub auxiliary: usize,
    pub end: usize,
}

impl BufferLayout {
    pub const fn new(base: usize) -> Self {
        let material = base;
        let velocity_x = material + WORLD_VOLUME;
        let velocity_y = velocity_x + WORLD_VOLUME;
        let velocity_z = velocity_y + WORLD_VOLUME;
        let flags = velocity_z + WORLD_VOLUME;
        let auxiliary = flags + WORLD_VOLUME;
        let end = auxiliary + WORLD_VOLUME;
        Self {
            material,
            velocity_x,
            velocity_y,
            velocity_z,
            flags,
            auxiliary,
            end,
        }
    }
}

/// Canonical front/back layouts.
pub const FRONT_LAYOUT: BufferLayout = BufferLayout::new(FRONT_OFFSET);
pub const BACK_LAYOUT: BufferLayout = BufferLayout::new(BACK_OFFSET);

/// Convenience constants for the front buffer.
pub const MATERIAL_OFFSET: usize = FRONT_LAYOUT.material;
pub const VELOCITY_X_OFFSET: usize = FRONT_LAYOUT.velocity_x;
pub const VELOCITY_Y_OFFSET: usize = FRONT_LAYOUT.velocity_y;
pub const VELOCITY_Z_OFFSET: usize = FRONT_LAYOUT.velocity_z;
pub const FLAGS_OFFSET: usize = FRONT_LAYOUT.flags;
pub const AUXILIARY_OFFSET: usize = FRONT_LAYOUT.auxiliary;

/// Number of voxels per chunk, exposed for layout documentation.
pub const CHUNK_VOXELS: usize = CHUNK_SIZE * CHUNK_SIZE * CHUNK_SIZE;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_layout_is_exact() {
        assert_eq!(BUFFER_BYTES, 12_582_912);
        assert_eq!(FRONT_LAYOUT.material, 0);
        assert_eq!(FRONT_LAYOUT.velocity_x, 2_097_152);
        assert_eq!(FRONT_LAYOUT.velocity_y, 4_194_304);
        assert_eq!(FRONT_LAYOUT.velocity_z, 6_291_456);
        assert_eq!(FRONT_LAYOUT.flags, 8_388_608);
        assert_eq!(FRONT_LAYOUT.auxiliary, 10_485_760);
        assert_eq!(FRONT_LAYOUT.end, 12_582_912);
        assert_eq!(BACK_LAYOUT.material, 12_582_912);
        assert_eq!(BACK_LAYOUT.end, 25_165_824);
    }

    #[test]
    fn arena_offsets_are_aligned_and_ordered() {
        assert_eq!(STATIC_COLOR_OFFSET, 25_165_824);
        assert_eq!(STATIC_COLOR_BYTES, 8_388_608);
        assert_eq!(CHUNK_META_OFFSET, 33_554_432);
        assert_eq!(CHUNK_META_BYTES, 262_144);
        assert_eq!(OUTBOX_OFFSET, 33_816_576);
        assert_eq!(OUTBOX_UNPADDED_STRIDE, 3_956);
        assert_eq!(OUTBOX_STRIDE, 3_968);
        assert_eq!(OUTBOX_BYTES, 16_252_928);
        assert_eq!(ARENA_BYTES, 50_069_504);
        const { assert!(ARENA_BYTES <= ARENA_RESERVE_BYTES) };
        for offset in [
            FRONT_OFFSET,
            BACK_OFFSET,
            STATIC_COLOR_OFFSET,
            CHUNK_META_OFFSET,
            OUTBOX_OFFSET,
        ] {
            assert_eq!(offset % 64, 0, "offset {offset} must be cache-line aligned");
        }
    }

    #[test]
    fn outbox_capacity_matches_neighbour_contact_areas() {
        assert_eq!(6 * 64 + 12 * 8 + 8, OUTBOX_ENTRIES_PER_CHUNK);
    }
}
