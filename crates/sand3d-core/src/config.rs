/// Default world width in voxels (X axis).
pub const WORLD_SIZE_X: usize = 128;
/// Default world height in voxels (Y axis).
pub const WORLD_SIZE_Y: usize = 128;
/// Default world depth in voxels (Z axis).
pub const WORLD_SIZE_Z: usize = 128;

/// Total number of voxels in the default world: 128^3.
pub const WORLD_VOLUME: usize = WORLD_SIZE_X * WORLD_SIZE_Y * WORLD_SIZE_Z;

/// Edge length of a simulation chunk.
pub const CHUNK_SIZE: usize = 8;

/// Number of chunks along X.
pub const CHUNKS_PER_AXIS_X: usize = WORLD_SIZE_X / CHUNK_SIZE;
/// Number of chunks along Y.
pub const CHUNKS_PER_AXIS_Y: usize = WORLD_SIZE_Y / CHUNK_SIZE;
/// Number of chunks along Z.
pub const CHUNKS_PER_AXIS_Z: usize = WORLD_SIZE_Z / CHUNK_SIZE;

/// Total number of chunks in the default world: 16^3 = 4096.
pub const CHUNK_COUNT: usize = CHUNKS_PER_AXIS_X * CHUNKS_PER_AXIS_Y * CHUNKS_PER_AXIS_Z;

/// Number of voxels in a single chunk: 8^3 = 512.
pub const VOXELS_PER_CHUNK: usize = CHUNK_SIZE * CHUNK_SIZE * CHUNK_SIZE;

/// Chunk index stride along X.
pub const CHUNK_STRIDE_X: usize = 1;
/// Chunk index stride along Y.
pub const CHUNK_STRIDE_Y: usize = CHUNKS_PER_AXIS_X;
/// Chunk index stride along Z.
pub const CHUNK_STRIDE_Z: usize = CHUNKS_PER_AXIS_X * CHUNKS_PER_AXIS_Y;

/// Default simulation frequency.
pub const TICK_HZ: u32 = 60;

/// Fixed simulation frequency used for deterministic replay tests.
pub const FIXED_DT_SECONDS: f32 = 1.0 / TICK_HZ as f32;

/// Validated world dimensions.
///
/// The initial implementation uses the default 128^3 world, but the type is
/// explicit so future region streaming can instantiate other sizes without
/// changing the addressing helpers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldConfig {
    pub size: [u32; 3],
    pub chunk_size: u32,
}

impl WorldConfig {
    pub const DEFAULT: Self = Self {
        size: [
            WORLD_SIZE_X as u32,
            WORLD_SIZE_Y as u32,
            WORLD_SIZE_Z as u32,
        ],
        chunk_size: CHUNK_SIZE as u32,
    };

    pub const fn new(size: [u32; 3], chunk_size: u32) -> Self {
        Self { size, chunk_size }
    }

    pub const fn volume(&self) -> usize {
        self.size[0] as usize * self.size[1] as usize * self.size[2] as usize
    }

    pub const fn chunk_count(&self) -> usize {
        let cx = self.size[0] as usize / self.chunk_size as usize;
        let cy = self.size[1] as usize / self.chunk_size as usize;
        let cz = self.size[2] as usize / self.chunk_size as usize;
        cx * cy * cz
    }

    /// Returns an error if dimensions are zero, not divisible by the chunk
    /// size, or if the volume overflows the addressable index space.
    pub fn validate(&self) -> Result<(), WorldConfigError> {
        if self.size.contains(&0) {
            return Err(WorldConfigError::ZeroDimension);
        }
        if self.chunk_size == 0 {
            return Err(WorldConfigError::ZeroChunkSize);
        }
        if self.size.iter().any(|&d| d % self.chunk_size != 0) {
            return Err(WorldConfigError::NotChunkAligned);
        }
        let volume = self.volume();
        if volume > u32::MAX as usize {
            return Err(WorldConfigError::TooLarge);
        }
        Ok(())
    }
}

impl Default for WorldConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldConfigError {
    ZeroDimension,
    ZeroChunkSize,
    NotChunkAligned,
    TooLarge,
}

impl core::fmt::Display for WorldConfigError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ZeroDimension => f.write_str("world dimensions must be non-zero"),
            Self::ZeroChunkSize => f.write_str("chunk size must be non-zero"),
            Self::NotChunkAligned => {
                f.write_str("world dimensions must be divisible by chunk size")
            }
            Self::TooLarge => f.write_str("world volume exceeds the u32 index space"),
        }
    }
}

impl std::error::Error for WorldConfigError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_world_has_expected_dimensions() {
        let cfg = WorldConfig::default();
        assert_eq!(cfg.size, [128, 128, 128]);
        assert_eq!(cfg.chunk_size, 8);
        assert_eq!(cfg.volume(), 2_097_152);
        assert_eq!(cfg.chunk_count(), 4_096);
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn rejects_invalid_configs() {
        assert_eq!(
            WorldConfig::new([0, 128, 128], 8).validate(),
            Err(WorldConfigError::ZeroDimension)
        );
        assert_eq!(
            WorldConfig::new([128, 128, 128], 0).validate(),
            Err(WorldConfigError::ZeroChunkSize)
        );
        assert_eq!(
            WorldConfig::new([127, 128, 128], 8).validate(),
            Err(WorldConfigError::NotChunkAligned)
        );
    }
}
