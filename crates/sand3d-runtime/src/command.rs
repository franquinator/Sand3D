use sand3d_core::Material;

/// Commands are the only supported way for the game, tools or network layer to
/// mutate the world. They are applied at the start of a simulation tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldCommand {
    SetVoxel {
        x: u32,
        y: u32,
        z: u32,
        material: Material,
    },
    Brush {
        center: [i32; 3],
        radius: u32,
        material: Material,
    },
    Clear,
    Pause,
    Resume,
}

/// FIFO command queue. The render/input thread pushes; the simulation thread
/// drains at the tick boundary.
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

    /// Removes and returns all pending commands in submission order.
    pub fn drain(&mut self) -> Vec<WorldCommand> {
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
