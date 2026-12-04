//! Structure-of-Arrays voxel storage.
//!
//! One `VoxelBuffer` holds six independent byte arrays. Velocities are stored
//! as two's-complement `u8` so every field has the same element type and whole
//! chunk rows can be copied with a single `copy_from_slice`.
//!
//! The canonical index is `x + y * W + z * W * H` (see `WorldLayout`). The
//! buffers themselves are plain `Vec<u8>`; the byte offsets documented in
//! `layout.rs` describe the single-arena 128^3 target, while this Phase 2
//! representation keeps one allocation per field as a safe equivalent. The
//! public API does not expose the allocator choice, so the arena can be
//! consolidated later without breaking callers.

use crate::material::Material;

/// Number of byte arrays that make up one voxel buffer.
pub const FIELD_COUNT: usize = 6;

/// One front or back double-buffer payload in SoA form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoxelBuffer {
    pub(crate) material: Vec<u8>,
    pub(crate) velocity_x: Vec<u8>,
    pub(crate) velocity_y: Vec<u8>,
    pub(crate) velocity_z: Vec<u8>,
    pub(crate) flags: Vec<u8>,
    pub(crate) auxiliary: Vec<u8>,
}

impl VoxelBuffer {
    /// Allocates a zeroed buffer (every voxel `Empty`, no velocity).
    pub fn zeroed(volume: usize) -> Self {
        Self {
            material: vec![0; volume],
            velocity_x: vec![0; volume],
            velocity_y: vec![0; volume],
            velocity_z: vec![0; volume],
            flags: vec![0; volume],
            auxiliary: vec![0; volume],
        }
    }

    /// Number of voxels in the buffer.
    #[inline]
    pub fn volume(&self) -> usize {
        self.material.len()
    }

    /// Material at a linear index.
    ///
    /// Every byte is a valid identifier. Identifiers without a registry entry
    /// are inert, but the stored value is preserved so edits and saves never
    /// silently turn custom materials into `Empty`. The index must be in
    /// bounds.
    #[inline]
    pub fn material(&self, index: usize) -> Material {
        Material::from_u8(self.material[index])
    }

    /// Writes the material at a linear index. The index must be in bounds.
    #[inline]
    pub fn set_material(&mut self, index: usize, material: Material) {
        self.material[index] = material.as_u8();
    }

    /// Raw material bytes, useful for mass accounting and the renderer.
    #[inline]
    pub fn materials(&self) -> &[u8] {
        &self.material
    }

    /// Raw flags bytes.
    #[inline]
    pub fn flags(&self) -> &[u8] {
        &self.flags
    }

    /// Raw auxiliary bytes.
    #[inline]
    pub fn auxiliary(&self) -> &[u8] {
        &self.auxiliary
    }

    /// Velocity at a linear index as signed components.
    #[inline]
    pub fn velocity(&self, index: usize) -> [i8; 3] {
        [
            self.velocity_x[index] as i8,
            self.velocity_y[index] as i8,
            self.velocity_z[index] as i8,
        ]
    }

    /// Writes velocity components at a linear index.
    #[inline]
    pub fn set_velocity(&mut self, index: usize, velocity: [i8; 3]) {
        self.velocity_x[index] = velocity[0] as u8;
        self.velocity_y[index] = velocity[1] as u8;
        self.velocity_z[index] = velocity[2] as u8;
    }

    /// Resets every field to zero, leaving both buffers identical.
    pub fn clear(&mut self) {
        self.material.fill(0);
        self.velocity_x.fill(0);
        self.velocity_y.fill(0);
        self.velocity_z.fill(0);
        self.flags.fill(0);
        self.auxiliary.fill(0);
    }

    /// Bytes copied when one chunk is resynchronised between buffers.
    #[inline]
    pub fn bytes_per_chunk(&self, chunk_size: usize) -> usize {
        FIELD_COUNT * chunk_size * chunk_size * chunk_size
    }

    /// Stable FNV-1a hash of every field.
    ///
    /// Used by determinism tests. Unknown material bytes are hashed as stored,
    /// so a corrupt buffer still produces a distinct hash.
    pub fn content_hash(&self) -> u64 {
        const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0000_0100_0000_01b3;

        let mut hash = OFFSET;
        for field in [
            &self.material,
            &self.velocity_x,
            &self.velocity_y,
            &self.velocity_z,
            &self.flags,
            &self.auxiliary,
        ] {
            for &byte in field {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(PRIME);
            }
        }
        hash
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeroed_buffer_is_empty() {
        let buffer = VoxelBuffer::zeroed(64);
        assert_eq!(buffer.volume(), 64);
        assert!(buffer.materials().iter().all(|&m| m == 0));
        assert_eq!(buffer.velocity(0), [0, 0, 0]);
    }

    #[test]
    fn material_and_velocity_round_trip() {
        let mut buffer = VoxelBuffer::zeroed(8);
        buffer.set_material(3, Material::Sand);
        buffer.set_velocity(3, [-4, 0, 127]);
        assert_eq!(buffer.material(3), Material::Sand);
        assert_eq!(buffer.velocity(3), [-4, 0, 127]);
    }

    #[test]
    fn custom_material_byte_is_preserved() {
        let mut buffer = VoxelBuffer::zeroed(1);
        buffer.material[0] = 200;
        assert_eq!(buffer.material(0), Material::from_u8(200));
    }

    #[test]
    fn clear_resets_every_field() {
        let mut buffer = VoxelBuffer::zeroed(4);
        buffer.set_material(1, Material::Wall);
        buffer.set_velocity(1, [1, 2, 3]);
        buffer.flags[1] = 9;
        buffer.auxiliary[1] = 7;
        buffer.clear();
        assert_eq!(buffer.material(1), Material::Empty);
        assert_eq!(buffer.velocity(1), [0, 0, 0]);
        assert_eq!(buffer.flags[1], 0);
        assert_eq!(buffer.auxiliary[1], 0);
    }
}
