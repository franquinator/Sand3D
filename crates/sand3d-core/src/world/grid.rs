use crate::config::WorldConfig;
use crate::voxel::FIELD_COUNT;

/// Config-aware indexing. The canonical helpers in `index.rs` are fixed to
/// 128^3; this layout follows `WorldConfig` so small test worlds and future
/// regions can reuse the same `World`.
#[derive(Clone, Copy, Debug)]
pub(super) struct WorldLayout {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) depth: usize,
    pub(super) chunk_size: usize,
    pub(super) chunks_x: usize,
    pub(super) chunks_y: usize,
    pub(super) chunk_stride_y: usize,
    pub(super) chunk_stride_z: usize,
}

impl WorldLayout {
    pub(super) fn new(config: &WorldConfig) -> Self {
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
    pub(super) fn in_bounds(&self, x: usize, y: usize, z: usize) -> bool {
        x < self.width && y < self.height && z < self.depth
    }

    #[inline(always)]
    pub(super) fn linear(&self, x: usize, y: usize, z: usize) -> usize {
        x + y * self.width + z * self.width * self.height
    }

    #[inline(always)]
    pub(super) fn chunk_index(&self, cx: usize, cy: usize, cz: usize) -> usize {
        cx + cy * self.chunk_stride_y + cz * self.chunk_stride_z
    }

    #[inline(always)]
    pub(super) fn chunk_index_at(&self, x: usize, y: usize, z: usize) -> usize {
        self.chunk_index(
            x / self.chunk_size,
            y / self.chunk_size,
            z / self.chunk_size,
        )
    }

    #[inline(always)]
    pub(super) fn chunk_index_of_linear(&self, index: usize) -> usize {
        let x = index % self.width;
        let y = (index / self.width) % self.height;
        let z = index / (self.width * self.height);
        self.chunk_index_at(x, y, z)
    }

    #[inline(always)]
    pub(super) fn chunk_coords(&self, chunk: usize) -> (usize, usize, usize) {
        let cx = chunk % self.chunks_x;
        let cy = (chunk / self.chunk_stride_y) % self.chunks_y;
        let cz = chunk / self.chunk_stride_z;
        (cx, cy, cz)
    }

    #[inline(always)]
    pub(super) fn volume(&self) -> usize {
        self.width * self.height * self.depth
    }

    #[inline(always)]
    pub(super) fn chunk_count(&self) -> usize {
        self.chunks_x * self.chunks_y * (self.depth / self.chunk_size)
    }

    #[inline(always)]
    pub(super) fn chunk_payload_bytes(&self) -> usize {
        FIELD_COUNT * self.chunk_size * self.chunk_size * self.chunk_size
    }
}
