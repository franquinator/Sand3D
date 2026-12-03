use crate::command::WorldCommand;
use crate::material::Material;

use super::World;

impl World {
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
