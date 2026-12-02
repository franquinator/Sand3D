//! Command vocabulary shared by the runtime, tools and replay.
//!
//! Commands are the only supported way for the game, tools or network layer to
//! mutate the world. The queue that carries them lives in `sand3d-runtime`;
//! the vocabulary itself lives in the core so `World` can apply edits headless,
//! without depending on any scheduling or presentation crate.

use crate::material::Material;

/// A deferred world edit or simulation control message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldCommand {
    /// Writes a single voxel. Out-of-bounds coordinates are ignored.
    SetVoxel {
        x: u32,
        y: u32,
        z: u32,
        material: Material,
    },
    /// Writes a sphere of voxels. `radius` is in voxels.
    Brush {
        center: [i32; 3],
        radius: u32,
        material: Material,
    },
    /// Empties the whole world.
    Clear,
    /// Stops advancing the simulation but keeps accepting edits.
    Pause,
    /// Resumes the simulation.
    Resume,
}

impl WorldCommand {
    /// Returns `true` for commands that mutate voxel data.
    #[inline]
    pub const fn is_edit(&self) -> bool {
        matches!(
            self,
            Self::SetVoxel { .. } | Self::Brush { .. } | Self::Clear
        )
    }
}
