use crate::config::{
    CHUNK_SIZE, CHUNK_STRIDE_Y, CHUNK_STRIDE_Z, CHUNKS_PER_AXIS_X, WORLD_SIZE_X, WORLD_SIZE_Y,
};

/// Canonical linear SoA index: `x + y * W + z * W * H`.
#[inline(always)]
pub const fn linear_index(x: usize, y: usize, z: usize) -> usize {
    x + y * WORLD_SIZE_X + z * WORLD_SIZE_X * WORLD_SIZE_Y
}

/// Linear index for an explicit world width/height.
#[inline(always)]
pub const fn linear_index_with(x: usize, y: usize, z: usize, width: usize, height: usize) -> usize {
    x + y * width + z * width * height
}

/// Chunk coordinate for a world coordinate.
#[inline(always)]
pub const fn chunk_coord(v: usize) -> usize {
    v >> 3
}

/// Local coordinate inside a chunk.
#[inline(always)]
pub const fn local_coord(v: usize) -> usize {
    v & (CHUNK_SIZE - 1)
}

/// Linear chunk index: `cx + cy * 16 + cz * 16 * 16`.
#[inline(always)]
pub const fn chunk_index(cx: usize, cy: usize, cz: usize) -> usize {
    cx + cy * CHUNKS_PER_AXIS_X + cz * CHUNK_STRIDE_Z
}

/// Chunk index from world coordinates.
#[inline(always)]
pub const fn chunk_index_at(x: usize, y: usize, z: usize) -> usize {
    chunk_index(chunk_coord(x), chunk_coord(y), chunk_coord(z))
}

/// Local linear index inside a chunk: `lx + ly * 8 + lz * 8 * 8`.
#[inline(always)]
pub const fn local_index(lx: usize, ly: usize, lz: usize) -> usize {
    lx + ly * CHUNK_SIZE + lz * CHUNK_SIZE * CHUNK_SIZE
}

/// Decodes a linear chunk index into `(cx, cy, cz)`.
#[inline(always)]
pub const fn chunk_coords(chunk: usize) -> (usize, usize, usize) {
    let cx = chunk % CHUNKS_PER_AXIS_X;
    let cy = (chunk / CHUNK_STRIDE_Y) % CHUNKS_PER_AXIS_X;
    let cz = chunk / CHUNK_STRIDE_Z;
    (cx, cy, cz)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_index_covers_every_voxel_exactly_once() {
        let mut seen = vec![false; crate::config::WORLD_VOLUME];
        for z in 0..crate::config::WORLD_SIZE_Z {
            for y in 0..crate::config::WORLD_SIZE_Y {
                for x in 0..crate::config::WORLD_SIZE_X {
                    let idx = linear_index(x, y, z);
                    assert!(!seen[idx], "duplicate index {idx}");
                    seen[idx] = true;
                }
            }
        }
        assert!(seen.iter().all(|&v| v));
    }

    #[test]
    fn last_voxel_index_is_volume_minus_one() {
        assert_eq!(linear_index(127, 127, 127), crate::config::WORLD_VOLUME - 1);
    }

    #[test]
    fn chunk_and_local_coordinates_round_trip() {
        for z in [0, 7, 8, 63, 127] {
            for y in [0, 7, 8, 63, 127] {
                for x in [0, 7, 8, 63, 127] {
                    let c = chunk_index_at(x, y, z);
                    let (cx, cy, cz) = chunk_coords(c);
                    assert_eq!(cx, chunk_coord(x));
                    assert_eq!(cy, chunk_coord(y));
                    assert_eq!(cz, chunk_coord(z));
                    assert_eq!(
                        local_index(local_coord(x), local_coord(y), local_coord(z)),
                        {
                            let lx = x & 7;
                            let ly = y & 7;
                            let lz = z & 7;
                            lx + ly * 8 + lz * 64
                        }
                    );
                }
            }
        }
    }

    #[test]
    fn chunk_count_is_4096() {
        assert_eq!(chunk_index(15, 15, 15), 4_095);
        assert_eq!(crate::config::CHUNK_COUNT, 4_096);
    }
}
