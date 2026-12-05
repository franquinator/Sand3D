use crate::material::{Material, MaterialSim, SimCell};
use crate::simulation::{ChunkScratch, MoveIntent, SimulationStats};
use crate::voxel::VoxelBuffer;

use super::World;

impl World {
    #[inline(always)]
    fn next_random_u64(&mut self) -> u64 {
        // xorshift64* (small, fast, non-crypto). Determinism is not required.
        let mut x = self.rng_state;
        if x == 0 { x = 0x9E37_79B9_7F4A_7C15; }
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    #[inline(always)]
    fn next_random_usize(&mut self, upper: usize) -> usize {
        if upper <= 1 { return 0; }
        (self.next_random_u64() as usize) % upper
    }

    /// Appends movement intentions for one active chunk.
    ///
    /// The front buffer is the only source of truth; this method never writes
    /// to either buffer. Intentions go to the caller-owned [`ChunkScratch`], so
    /// several workers can call this concurrently through an immutable
    /// `&World`.
    ///
    /// Each material contributes a precomputed, priority-sorted and rotated
    /// list of active kernel cells. The loop stops at the first cell that can
    /// receive the material, so its cost is proportional to the cells the
    /// material actually uses, not to the full 3x3x3 neighbourhood.
    pub fn simulate_chunk(&self, chunk: usize, scratch: &mut ChunkScratch) {
        if chunk >= self.layout.chunk_count() || !self.chunk_meta[chunk].is_active() {
            return;
        }

        let chunk_size = self.layout.chunk_size;
        let (cx, cy, cz) = self.layout.chunk_coords(chunk);
        let x0 = cx * chunk_size;
        let y0 = cy * chunk_size;
        let z0 = cz * chunk_size;
        let width = self.layout.width;
        let height = self.layout.height;
        let depth = self.layout.depth;
        let materials = self.front.materials();
        let sim = self.materials.sim_table();
        let offsets = kernel_offsets(width, height);

        for local_z in 0..chunk_size {
            let z = z0 + local_z;
            for local_y in 0..chunk_size {
                let y = y0 + local_y;
                let row_start = self.layout.linear(x0, y, z);
                for local_x in 0..chunk_size {
                    let x = x0 + local_x;
                    let index = row_start + local_x;
                    let material_byte = materials[index];
                    if material_byte == 0 {
                        continue;
                    }

                    let material = &sim[material_byte as usize];
                    if !material.is_movable() {
                        continue;
                    }

                    // Rotation is randomized per cell/tick to avoid directional bias.
                    let rotation = mix_rotation(self.tick, index as u64);

                    // Nearly every voxel is away from the world shell, so its
                    // whole 3x3x3 neighbourhood is in bounds and the target can
                    // be reached with a single precomputed linear offset.
                    let interior = is_interior(x, y, z, width, height, depth);
                    let cells = &material.rotations[rotation];
                    let count = cells.count as usize;
                    for cell in &cells.cells[..count] {
                        let target = if interior {
                            index.wrapping_add_signed(offsets[cell.kernel_index as usize])
                        } else {
                            match neighbor_index(x, y, z, *cell, width, height, depth) {
                                Some(target) => target,
                                None => continue,
                            }
                        };
                        let (dx, dy, dz) = cell.coords();
                        if dy == 0 {
                            // Prevent endless horizontal shuffling ("boiling") on flat surfaces.
                            // Always allow flow into a gap; otherwise only spread occasionally.
                            let ty = (target / width) % height;
                            let below_empty = ty > 0 && materials[target - width] == 0;
                            if !below_empty {
                                let spread_gate = mix_rotation(self.tick ^ 0x55AA_55AA_55AA_55AA, index as u64 ^ ((dx as i64 as u64).wrapping_mul(3)) ^ ((dz as i64 as u64).wrapping_mul(7)));
                                if (spread_gate & 1) != 0 {
                                    continue;
                                }
                            }
                        }
                        if can_enter(materials, sim, material_byte, material.density, target) {
                            scratch.push(index, target, Material::from_u8(material_byte));
                            break;
                        }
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
    /// contested target. A winner is skipped if the source no longer holds its
    /// material or the destination cannot be entered in the back buffer.
    ///
    /// A non-empty destination is displaced only when it is movable and the
    /// source is strictly denser. Displacement swaps both materials, which
    /// conserves the mass of every material exactly.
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
            moves.sort_unstable_by_key(|intent| intent.target);

            let mut cursor = 0;
            while cursor < moves.len() {
                let target = moves[cursor].target;
                let group_start = cursor;
                while cursor < moves.len() && moves[cursor].target == target {
                    cursor += 1;
                }
                let group_len = cursor - group_start;
                let winner_index = group_start + self.next_random_usize(group_len);
                let winner = moves[winner_index];
                stats.moves_blocked += (group_len as u64).saturating_sub(1);

                let source_index = winner.source as usize;
                let target_index = target as usize;

                // The back buffer is the live state. A source may have been
                // displaced by an earlier move of this same phase.
                if self.back.material(source_index) != winner.material {
                    stats.moves_blocked += 1;
                    continue;
                }

                let target_material = self.back.material(target_index);
                if target_material.is_empty() {
                    self.back.set_material(source_index, Material::Empty);
                    self.back.set_material(target_index, winner.material);
                    stats.moves_applied += 1;
                } else {
                    let source = self.materials.sim(winner.material);
                    let target_sim = self.materials.sim(target_material);
                    if target_sim.is_displaceable() && source.density > target_sim.density {
                        self.back.set_material(source_index, target_material);
                        self.back.set_material(target_index, winner.material);
                        stats.moves_applied += 1;
                        stats.moves_displaced += 1;
                    } else {
                        stats.moves_blocked += 1;
                        continue;
                    }
                }

                let source_chunk = self.layout.chunk_index_of_linear(source_index);
                let target_chunk = self.layout.chunk_index_of_linear(target_index);
                self.chunk_meta[source_chunk].mark_dirty();
                self.chunk_meta[target_chunk].mark_dirty();
            }
        }

        self.refresh_activation_after_moves(scratches, &moves);
        self.simulation.add(stats);
        stats
    }

    /// Recomputes every active flag from the front buffer.
    ///
    /// Normal edits maintain the flag incrementally. This scan is for loaded
    /// worlds, tooling and diagnostics; it visits the whole volume.
    pub fn refresh_active_flags(&mut self) {
        for chunk in 0..self.layout.chunk_count() {
            if self.chunk_has_movable(&self.front, chunk) {
                self.chunk_meta[chunk].mark_active();
            } else {
                self.chunk_meta[chunk].clear_active();
            }
        }
    }

    /// Updates active flags after a phase: touched chunks stay awake, their
    /// neighbours are re-scanned, and untouched chunks sleep.
    fn refresh_activation_after_moves(&mut self, scratches: &[ChunkScratch], moves: &[MoveIntent]) {
        let chunk_count = self.layout.chunk_count();
        let mut touched = vec![false; chunk_count];
        for intent in moves {
            let source = self.layout.chunk_index_of_linear(intent.source as usize);
            let target = self.layout.chunk_index_of_linear(intent.target as usize);
            touched[source] = true;
            touched[target] = true;
        }

        let mut near_touched = vec![false; chunk_count];
        let max_x = self.layout.chunks_x - 1;
        let max_y = self.layout.chunks_y - 1;
        let max_z = (self.layout.depth / self.layout.chunk_size) - 1;
        for chunk in 0..chunk_count {
            if !touched[chunk] {
                continue;
            }
            near_touched[chunk] = true;
            let (cx, cy, cz) = self.layout.chunk_coords(chunk);
            if cx > 0 {
                near_touched[self.layout.chunk_index(cx - 1, cy, cz)] = true;
            }
            if cx < max_x {
                near_touched[self.layout.chunk_index(cx + 1, cy, cz)] = true;
            }
            if cy > 0 {
                near_touched[self.layout.chunk_index(cx, cy - 1, cz)] = true;
            }
            if cy < max_y {
                near_touched[self.layout.chunk_index(cx, cy + 1, cz)] = true;
            }
            if cz > 0 {
                near_touched[self.layout.chunk_index(cx, cy, cz - 1)] = true;
            }
            if cz < max_z {
                near_touched[self.layout.chunk_index(cx, cy, cz + 1)] = true;
            }
        }

        let mut rescan: Vec<u32> = Vec::new();
        for scratch in scratches {
            rescan.extend_from_slice(scratch.simulated_chunk_ids());
        }
        for (chunk, &near) in near_touched.iter().enumerate() {
            if near {
                rescan.push(chunk as u32);
            }
        }
        rescan.sort_unstable();
        rescan.dedup();

        for &chunk_u32 in &rescan {
            let chunk = chunk_u32 as usize;
            if touched[chunk] {
                self.chunk_meta[chunk].mark_active();
            } else if near_touched[chunk] {
                if self.chunk_has_movable(&self.back, chunk) {
                    self.chunk_meta[chunk].mark_active();
                } else {
                    self.chunk_meta[chunk].clear_active();
                }
            } else {
                // Simulated, no moves, no touched neighbour => safe to sleep.
                self.chunk_meta[chunk].clear_active();
            }
        }
    }

    /// `true` if any voxel in the chunk can move or be displaced right now.
    ///
    /// This is the sleeping heuristic: it uses the same rule as the automaton
    /// so a chunk with a pending density swap is kept awake.
    fn chunk_has_movable(&self, buffer: &VoxelBuffer, chunk: usize) -> bool {
        let chunk_size = self.layout.chunk_size;
        let (cx, cy, cz) = self.layout.chunk_coords(chunk);
        let x0 = cx * chunk_size;
        let y0 = cy * chunk_size;
        let z0 = cz * chunk_size;

        let width = self.layout.width;
        let height = self.layout.height;
        let depth = self.layout.depth;
        let materials = buffer.materials();
        let sim = self.materials.sim_table();
        let offsets = kernel_offsets(width, height);

        for local_z in 0..chunk_size {
            let z = z0 + local_z;
            for local_y in 0..chunk_size {
                let y = y0 + local_y;
                let row_start = self.layout.linear(x0, y, z);
                for local_x in 0..chunk_size {
                    let x = x0 + local_x;
                    let index = row_start + local_x;
                    let material_byte = materials[index];
                    if material_byte == 0 {
                        continue;
                    }

                    let material = &sim[material_byte as usize];
                    if !material.is_movable() {
                        continue;
                    }

                    let interior = is_interior(x, y, z, width, height, depth);
                    // Rotations only reorder the same set of cells, so any
                    // rotation is equivalent for an existence check.
                    let cells = &material.rotations[0];
                    let count = cells.count as usize;
                    for cell in &cells.cells[..count] {
                        let target = if interior {
                            index.wrapping_add_signed(offsets[cell.kernel_index as usize])
                        } else {
                            match neighbor_index(x, y, z, *cell, width, height, depth) {
                                Some(target) => target,
                                None => continue,
                            }
                        };
                        if can_enter(materials, sim, material_byte, material.density, target) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    pub(super) fn wake_neighbors_active(&self, chunk: usize) {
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
}

#[inline(always)]
fn mix_rotation(tick: u64, index: u64) -> usize {
    let mut x = tick
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(index.wrapping_mul(0xBF58_476D_1CE4_E5B9));
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x as usize) & 3
}

/// Scratch-free linear offsets for every cell of the 3x3x3 kernel.
///
/// Building this table is cheap and is done once per chunk, outside the voxel
/// loop. `index + offset` is only valid for interior voxels; boundary voxels use
/// [`neighbor_index`] instead.
#[inline(always)]
fn kernel_offsets(width: usize, height: usize) -> [isize; 27] {
    let stride_y = width as isize;
    let stride_z = (width * height) as isize;
    let mut offsets = [0isize; 27];
    let mut index = 0;
    while index < 27 {
        let (dx, dy, dz) = crate::material::MovementKernel::coords_of(index);
        offsets[index] = dx as isize + dy as isize * stride_y + dz as isize * stride_z;
        index += 1;
    }
    offsets
}

/// `true` when every neighbour of `(x, y, z)` is inside the world.
#[inline(always)]
fn is_interior(x: usize, y: usize, z: usize, width: usize, height: usize, depth: usize) -> bool {
    x > 0 && x + 1 < width && y > 0 && y + 1 < height && z > 0 && z + 1 < depth
}

/// Returns the linear index of a kernel cell, or `None` when it leaves the
/// world. The caller already knows the source is in bounds.
#[inline(always)]
fn neighbor_index(
    x: usize,
    y: usize,
    z: usize,
    cell: SimCell,
    width: usize,
    height: usize,
    depth: usize,
) -> Option<usize> {
    let (dx, dy, dz) = cell.coords();
    // Wrapping keeps negative offsets cheap: they become huge unsigned values
    // that the single bound check rejects without a signed comparison.
    let nx = x.wrapping_add_signed(dx as isize);
    if nx >= width {
        return None;
    }
    let ny = y.wrapping_add_signed(dy as isize);
    if ny >= height {
        return None;
    }
    let nz = z.wrapping_add_signed(dz as isize);
    if nz >= depth {
        return None;
    }
    Some(nx + ny * width + nz * width * height)
}

/// Movement rule: an empty target is always enterable; an occupied target only
/// when it can be displaced and the source is strictly denser.
///
/// The same-material short-circuit is the common case when scanning a packed
/// material: an equal identifier always means equal density, so no table lookup
/// is needed to reject it.
#[inline(always)]
fn can_enter(
    materials: &[u8],
    sim: &[MaterialSim; 256],
    source_material: u8,
    source_density: u8,
    target: usize,
) -> bool {
    let target_material = materials[target];
    if target_material == 0 {
        return true;
    }
    if target_material == source_material {
        return false;
    }
    let target = &sim[target_material as usize];
    target.is_displaceable() && source_density > target.density
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::{MaterialDefinition, MaterialRegistry, MovementKernel, Rgba8};

    #[test]
    fn can_enter_requires_empty_or_a_strictly_lighter_displaceable_target() {
        let mut registry = MaterialRegistry::new();
        let gravel = registry
            .create(MaterialDefinition::new(
                "Gravel",
                Rgba8::MISSING,
                100,
                MovementKernel::powder(),
            ))
            .unwrap();
        let water = registry
            .create(MaterialDefinition::new(
                "Water",
                Rgba8::MISSING,
                60,
                MovementKernel::liquid(),
            ))
            .unwrap();
        let sim = registry.sim_table();
        let materials = [
            Material::Empty.as_u8(),
            Material::Sand.as_u8(),
            Material::Wall.as_u8(),
            gravel.as_u8(),
            water.as_u8(),
        ];

        // Empty is always enterable, whatever the source density.
        assert!(can_enter(&materials, sim, Material::Sand.as_u8(), 1, 0));
        // Equal density blocks the swap.
        assert!(!can_enter(&materials, sim, gravel.as_u8(), 100, 3));
        // A denser source displaces a lighter movable material.
        assert!(can_enter(&materials, sim, gravel.as_u8(), 100, 4));
        // A lighter source cannot displace a denser material.
        assert!(!can_enter(&materials, sim, water.as_u8(), 60, 1));
        // Static materials are never displaceable, even with a higher density.
        assert!(!can_enter(&materials, sim, gravel.as_u8(), 255, 2));
    }

    #[test]
    fn static_materials_are_not_movable_or_displaceable() {
        let registry = MaterialRegistry::new();
        let wall = registry.sim(Material::Wall);
        assert!(!wall.is_movable());
        assert!(!wall.is_displaceable());

        let sand = registry.sim(Material::Sand);
        assert!(sand.is_movable());
        assert!(sand.is_displaceable());
    }
}
