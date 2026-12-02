pub use sand3d_core::WorldCommand;

/// FIFO command queue. The render/input thread pushes; the simulation thread
/// drains at the tick boundary.
///
/// The command vocabulary itself lives in `sand3d-core` so `World` can apply
/// edits without depending on this crate. It is re-exported here because the
/// runtime is the normal boundary for game code.
#[derive(Clone, Debug, Default)]
pub struct CommandQueue {
    pending: Vec<WorldCommand>,
}

impl CommandQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, command: WorldCommand) {
        self.pending.push(command);
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn clear(&mut self) {
        self.pending.clear();
    }

    /// Removes and returns all pending commands in submission order.
    pub fn drain(&mut self) -> Vec<WorldCommand> {
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sand3d_core::Material;

    #[test]
    fn commands_are_drained_in_order() {
        let mut queue = CommandQueue::new();
        queue.push(WorldCommand::Pause);
        queue.push(WorldCommand::SetVoxel {
            x: 1,
            y: 2,
            z: 3,
            material: Material::Sand,
        });
        assert_eq!(queue.len(), 2);
        let drained = queue.drain();
        assert_eq!(drained.len(), 2);
        assert!(matches!(drained[0], WorldCommand::Pause));
        assert!(matches!(drained[1], WorldCommand::SetVoxel { .. }));
        assert!(queue.is_empty());
    }

    #[test]
    fn commands_classify_edits() {
        assert!(
            WorldCommand::SetVoxel {
                x: 0,
                y: 0,
                z: 0,
                material: Material::Sand,
            }
            .is_edit()
        );
        assert!(WorldCommand::Clear.is_edit());
        assert!(!WorldCommand::Pause.is_edit());
        assert!(!WorldCommand::Resume.is_edit());
    }
}
