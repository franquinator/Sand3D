use crate::material::Material;
use crate::simulation::{ChunkScratch, MoveIntent, SimulationStats};
use crate::voxel::VoxelBuffer;

use super::World;

impl World {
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
            if !touched_flag[c] {
                continue;
            }
            near_touched[c] = true;
            let (cx, cy, cz) = self.layout.chunk_coords(c);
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
        // Add touched chunks and their neighbors (near_touched already computed).
        for c in 0..chunk_count {
            if near_touched[c] {
                rescan.push(c as u32);
            }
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
