//! Per-chunk coordination metadata.
//!
//! Every entry is padded to a full cache line so two chunks processed by
//! different workers never share a cache line. The flags are the only atomics
//! in the world data path, and they are used exclusively for scheduling and
//! hand-off; voxel arrays stay plain bytes.

use core::sync::atomic::{AtomicU8, AtomicU32, Ordering};

/// The chunk changed during the last completed tick and its back-buffer copy
/// must be refreshed at the next tick boundary. It is also the renderer's
/// signal that the chunk needs remeshing.
pub const CHUNK_DIRTY: u8 = 1 << 0;
/// The chunk contains falling material and is a candidate for simulation.
pub const CHUNK_ACTIVE: u8 = 1 << 1;

/// Cache-line sized chunk metadata.
#[repr(C, align(64))]
#[derive(Debug)]
pub struct ChunkMeta {
    flags: AtomicU8,
    /// Bumped whenever the chunk content changes. Save/replay and render caches
    /// can compare generations instead of copying data.
    generation: AtomicU32,
}

impl Default for ChunkMeta {
    fn default() -> Self {
        Self::new()
    }
}

impl ChunkMeta {
    pub const fn new() -> Self {
        Self {
            flags: AtomicU8::new(0),
            generation: AtomicU32::new(0),
        }
    }

    #[inline]
    pub fn flags(&self) -> u8 {
        self.flags.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn is_dirty(&self) -> bool {
        self.flags() & CHUNK_DIRTY != 0
    }

    #[inline]
    pub fn mark_dirty(&self) {
        self.flags.fetch_or(CHUNK_DIRTY, Ordering::Relaxed);
        self.bump_generation();
    }

    #[inline]
    pub fn clear_dirty(&self) {
        self.flags.fetch_and(!CHUNK_DIRTY, Ordering::Relaxed);
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.flags() & CHUNK_ACTIVE != 0
    }

    #[inline]
    pub fn mark_active(&self) {
        self.flags.fetch_or(CHUNK_ACTIVE, Ordering::Relaxed);
    }

    #[inline]
    pub fn clear_active(&self) {
        self.flags.fetch_and(!CHUNK_ACTIVE, Ordering::Relaxed);
    }

    #[inline]
    pub fn generation(&self) -> u32 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Bumps the content generation without marking the chunk dirty. Used when
    /// both buffers are updated together (for example a full clear).
    #[inline]
    pub fn bump_generation(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_meta_fits_one_cache_line() {
        assert_eq!(core::mem::size_of::<ChunkMeta>(), 64);
        assert_eq!(core::mem::align_of::<ChunkMeta>(), 64);
    }

    #[test]
    fn dirty_and_active_flags_are_independent() {
        let meta = ChunkMeta::new();
        assert!(!meta.is_dirty());
        assert!(!meta.is_active());

        meta.mark_dirty();
        assert!(meta.is_dirty());
        assert!(!meta.is_active());

        meta.mark_active();
        assert!(meta.is_dirty());
        assert!(meta.is_active());

        meta.clear_dirty();
        assert!(!meta.is_dirty());
        assert!(meta.is_active());

        meta.clear_active();
        assert!(!meta.is_active());
    }

    #[test]
    fn marking_dirty_bumps_generation() {
        let meta = ChunkMeta::new();
        assert_eq!(meta.generation(), 0);
        meta.mark_dirty();
        meta.mark_dirty();
        assert_eq!(meta.generation(), 2);
    }
}
