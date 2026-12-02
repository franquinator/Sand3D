//! Runtime orchestration: command queue, pause state and tick lifecycle.
//!
//! The runtime is the normal boundary for game code. Input, tools, scripting or
//! networking push commands; the runtime drains them at the tick boundary and
//! asks [`World`] to advance. The renderer reads a [`FrameSnapshot`] and the
//! front buffer, never the buffer being written.

use core::fmt;

use sand3d_core::{TickStats, World, WorldCommand, WorldConfig, WorldError};

use crate::command::CommandQueue;
use crate::snapshot::FrameSnapshot;

/// Owns a world and the command boundary around it.
pub struct SandRuntime {
    world: World,
    commands: CommandQueue,
    paused: bool,
    last_stats: TickStats,
}

impl SandRuntime {
    /// Creates an empty runtime.
    pub fn new(config: WorldConfig) -> Result<Self, WorldError> {
        Ok(Self {
            world: World::new(config)?,
            commands: CommandQueue::new(),
            paused: false,
            last_stats: TickStats::default(),
        })
    }

    /// Creates a runtime with the deterministic demo scene.
    pub fn with_demo_scene(config: WorldConfig) -> Result<Self, WorldError> {
        Ok(Self {
            world: World::with_demo_scene(config)?,
            commands: CommandQueue::new(),
            paused: false,
            last_stats: TickStats::default(),
        })
    }

    /// Read-only access to the world, for diagnostics and mass accounting.
    #[inline]
    pub fn world(&self) -> &World {
        &self.world
    }

    /// Mutable access to the command queue.
    ///
    /// Game/tool code should prefer [`SandRuntime::push`].
    #[inline]
    pub fn queue(&mut self) -> &mut CommandQueue {
        &mut self.commands
    }

    /// Queues one command for the next tick.
    #[inline]
    pub fn push(&mut self, command: WorldCommand) {
        self.commands.push(command);
    }

    /// Number of commands waiting for the next tick.
    #[inline]
    pub fn pending_commands(&self) -> usize {
        self.commands.len()
    }

    /// Whether simulation ticks are currently suppressed.
    #[inline]
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Pauses simulation. Edits are still accepted and applied.
    #[inline]
    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// Resumes simulation.
    #[inline]
    pub fn resume(&mut self) {
        self.paused = false;
    }

    /// Counters from the last completed tick.
    #[inline]
    pub fn last_stats(&self) -> TickStats {
        self.last_stats
    }

    /// Runs one tick.
    ///
    /// `Pause` and `Resume` are consumed by the runtime. Edit commands are
    /// applied even while paused, but the tick counter does not advance until
    /// simulation resumes.
    pub fn tick(&mut self) -> TickStats {
        self.tick_with(|_world| {})
    }

    /// Runs one tick with a simulation hook.
    ///
    /// The hook runs after commands are applied and before the buffer swap.
    /// This is the seam the checkerboard scheduler uses in Phase 4: the hook can
    /// borrow the scheduler, run both phases over the world's back buffer and
    /// mark touched chunks dirty. While paused the hook is not called and the
    /// tick counter does not advance, but queued edits are still applied.
    pub fn tick_with<F>(&mut self, simulate: F) -> TickStats
    where
        F: FnOnce(&mut World),
    {
        let edits = self.take_edits();

        let stats = if self.paused {
            let (commands_applied, changed_voxels) = self.world.apply_commands(&edits);
            TickStats {
                tick: self.world.tick_count(),
                commands_applied,
                changed_voxels,
                dirty_chunks: self.world.dirty_chunk_count(),
                active_chunks: self.world.active_chunk_count(),
                resynced_chunks: 0,
                resynced_bytes: 0,
            }
        } else {
            self.world.tick_with(&edits, simulate)
        };

        self.last_stats = stats;
        stats
    }

    /// Drains the command queue, updating pause state on the way.
    fn take_edits(&mut self) -> Vec<WorldCommand> {
        let mut edits = Vec::with_capacity(self.commands.len());
        for command in self.commands.drain() {
            match command {
                WorldCommand::Pause => self.paused = true,
                WorldCommand::Resume => self.paused = false,
                edit => edits.push(edit),
            }
        }
        edits
    }

    /// Snapshot describing the state the renderer may consume next.
    pub fn snapshot(&self) -> FrameSnapshot {
        FrameSnapshot {
            tick: self.world.tick_count(),
            front_buffer: self.world.front_buffer(),
            dirty_chunks: self.world.dirty_chunk_count(),
            active_chunks: self.world.active_chunk_count(),
        }
    }

    /// Iterates the chunks the renderer must remesh.
    pub fn dirty_chunks(&self) -> impl Iterator<Item = u32> + '_ {
        self.world.dirty_chunks()
    }
}

impl fmt::Debug for SandRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SandRuntime")
            .field("tick", &self.world.tick_count())
            .field("paused", &self.paused)
            .field("pending_commands", &self.commands.len())
            .field("front_buffer", &self.world.front_buffer())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sand3d_core::Material;

    fn small_config() -> WorldConfig {
        WorldConfig::new([16, 16, 16], 8)
    }

    #[test]
    fn tick_applies_commands_and_advances() {
        let mut runtime = SandRuntime::new(small_config()).unwrap();
        runtime.push(WorldCommand::SetVoxel {
            x: 2,
            y: 3,
            z: 4,
            material: Material::Sand,
        });
        runtime.push(WorldCommand::SetVoxel {
            x: 2,
            y: 3,
            z: 5,
            material: Material::Wall,
        });

        let stats = runtime.tick();
        assert_eq!(stats.tick, 1);
        assert_eq!(stats.commands_applied, 2);
        assert_eq!(stats.changed_voxels, 2);
        assert_eq!(runtime.world().tick_count(), 1);
        assert_eq!(runtime.world().get(2, 3, 4), Material::Sand);
        assert_eq!(runtime.world().get(2, 3, 5), Material::Wall);
        assert_eq!(runtime.pending_commands(), 0);
    }

    #[test]
    fn pause_applies_edits_without_advancing_the_tick() {
        let mut runtime = SandRuntime::new(small_config()).unwrap();
        runtime.push(WorldCommand::Pause);
        let stats = runtime.tick();
        assert!(runtime.is_paused());
        assert_eq!(stats.tick, 0);
        assert_eq!(runtime.world().tick_count(), 0);

        runtime.push(WorldCommand::SetVoxel {
            x: 1,
            y: 1,
            z: 1,
            material: Material::Sand,
        });
        let stats = runtime.tick();
        assert_eq!(stats.changed_voxels, 1);
        assert_eq!(runtime.world().get(1, 1, 1), Material::Sand);
        assert_eq!(runtime.world().tick_count(), 0);

        runtime.push(WorldCommand::Resume);
        runtime.tick();
        assert!(!runtime.is_paused());
        assert_eq!(runtime.world().tick_count(), 1);
    }

    #[test]
    fn snapshot_reflects_world_state() {
        let mut runtime = SandRuntime::with_demo_scene(small_config()).unwrap();
        runtime.push(WorldCommand::SetVoxel {
            x: 5,
            y: 5,
            z: 5,
            material: Material::Sand,
        });
        runtime.tick();

        let snapshot = runtime.snapshot();
        assert_eq!(snapshot.tick, 1);
        assert_eq!(snapshot.front_buffer, 1);
        assert!(snapshot.active_chunks > 0);
        assert!(snapshot.dirty_chunks > 0);
        assert_eq!(runtime.dirty_chunks().count() as u32, snapshot.dirty_chunks);
    }

    #[test]
    fn tick_with_runs_the_simulation_hook_once() {
        use std::sync::atomic::{AtomicU32, Ordering};

        let calls = AtomicU32::new(0);
        let mut runtime = SandRuntime::new(small_config()).unwrap();
        let stats = runtime.tick_with(|_world| {
            calls.fetch_add(1, Ordering::Relaxed);
        });

        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(stats.tick, 1);
        assert_eq!(runtime.world().tick_count(), 1);
    }

    #[test]
    fn paused_tick_does_not_run_the_simulation_hook() {
        let mut runtime = SandRuntime::new(small_config()).unwrap();
        runtime.pause();
        let mut ran = false;
        let stats = runtime.tick_with(|_world| ran = true);
        assert!(!ran);
        assert_eq!(stats.tick, 0);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn scheduler_visits_both_phases_inside_a_tick() {
        use crate::native::NativeScheduler;
        use crate::scheduler::{ChunkScheduler, Phase, chunks_for_phase};
        use std::sync::atomic::{AtomicU32, Ordering};

        let mut runtime = SandRuntime::new(small_config()).unwrap();
        let mut scheduler = NativeScheduler::new(4);
        let visits = AtomicU32::new(0);

        let stats = runtime.tick_with(|_world| {
            for phase in [Phase::Red, Phase::Black] {
                let chunks = chunks_for_phase(phase);
                scheduler.execute(phase, &chunks, |_chunk| {
                    visits.fetch_add(1, Ordering::Relaxed);
                });
            }
        });

        assert_eq!(stats.tick, 1);
        assert_eq!(visits.load(Ordering::Relaxed), 4096);
    }
}
