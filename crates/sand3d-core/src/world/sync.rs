use crate::voxel::VoxelBuffer;

use super::{ResyncStats, World, WorldLayout};

impl World {
    /// Copies every dirty chunk from `front` to `back` and clears dirty flags.
    pub(super) fn resync_dirty(&mut self) -> ResyncStats {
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

    pub(super) fn clear_all_dirty(&mut self) {
        for meta in &self.chunk_meta {
            meta.clear_dirty();
        }
    }
}

/// Copies one row (a contiguous run along X) between two buffers.
pub(super) fn copy_row(
    dst: &mut VoxelBuffer,
    src: &VoxelBuffer,
    dst_start: usize,
    src_start: usize,
    len: usize,
) {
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
