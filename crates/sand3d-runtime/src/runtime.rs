//! Runtime orchestration: command queue, pause state and tick lifecycle.
//!
//! The runtime is the normal boundary for game code. Input, tools, scripting or
//! networking push commands; the runtime drains them at the tick boundary and
//! asks [`World`] to advance. The renderer reads a [`FrameSnapshot`] and the
//! front buffer, never the buffer being written.
//!
//! # Checkerboard tick
//!
//! On native targets the runtime owns a [`crate::NativeScheduler`]; on WASM it
//! falls back to the deterministic single-thread scheduler until the web worker
//! transport is wired in Phase 6. Each tick runs the red and black chunk phases
//! in order, merges the per-worker outboxes and applies the winning moves to the
//! back buffer.

use core::fmt;

use sand3d_core::{
    ChunkScratch, Material, MaterialDefinition, MaterialError, MaterialRegistry, MovementKernel,
    Rgba8, TickStats, World, WorldCommand, WorldConfig, WorldError,
};

use crate::command::CommandQueue;
#[cfg(not(target_arch = "wasm32"))]
use crate::native::NativeScheduler;
#[cfg(target_arch = "wasm32")]
use crate::scheduler::SingleThreadScheduler;
use crate::scheduler::{ChunkScheduler, Phase, SchedulerConfig};
use crate::snapshot::FrameSnapshot;

/// Scheduler selected for this runtime.
enum Backend {
    #[cfg(not(target_arch = "wasm32"))]
    Native(NativeScheduler),
    #[cfg(target_arch = "wasm32")]
    Single(SingleThreadScheduler),
}

impl Backend {
    fn new(config: SchedulerConfig) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self::Native(NativeScheduler::from_config(config))
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = config;
            Self::Single(SingleThreadScheduler)
        }
    }

    fn execute<F>(&mut self, phase: Phase, chunks: &[u32], task: F) -> Vec<ChunkScratch>
    where
        F: Fn(u32, &mut ChunkScratch) + Sync,
    {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Native(scheduler) => scheduler.execute(phase, chunks, task),
            #[cfg(target_arch = "wasm32")]
            Self::Single(scheduler) => scheduler.execute(phase, chunks, task),
        }
    }
}

/// Owns a world and the command boundary around it.
pub struct SandRuntime {
    world: World,
    commands: CommandQueue,
    paused: bool,
    last_stats: TickStats,
    backend: Backend,
    scheduler_config: SchedulerConfig,
    /// Chunk ids of the red (`0`) and black (`1`) phases, config-aware.
    phase_chunks: [Vec<u32>; 2],
}

impl SandRuntime {
    /// Creates an empty runtime with the default scheduler.
    pub fn new(config: WorldConfig) -> Result<Self, WorldError> {
        Self::with_scheduler(config, SchedulerConfig::default())
    }

    /// Creates an empty runtime with an explicit scheduler configuration.
    pub fn with_scheduler(
        config: WorldConfig,
        scheduler_config: SchedulerConfig,
    ) -> Result<Self, WorldError> {
        Self::from_world(World::new(config)?, scheduler_config)
    }

    /// Creates a runtime with the deterministic demo scene.
    pub fn with_demo_scene(config: WorldConfig) -> Result<Self, WorldError> {
        Self::with_demo_scene_and_scheduler(config, SchedulerConfig::default())
    }

    /// Creates a demo runtime with an explicit scheduler configuration.
    ///
    /// On top of the built-in `Sand` and `Wall`, the demo registers a material
    /// for every kernel preset the engine supports today: a denser powder, a
    /// liquid and a gas.
    pub fn with_demo_scene_and_scheduler(
        config: WorldConfig,
        scheduler_config: SchedulerConfig,
    ) -> Result<Self, WorldError> {
        let world = World::with_demo_scene_and_materials(config, demo_material_registry())?;
        Self::from_world(world, scheduler_config)
    }

    fn from_world(world: World, scheduler_config: SchedulerConfig) -> Result<Self, WorldError> {
        let phase_chunks = [world.chunks_for_parity(0), world.chunks_for_parity(1)];
        Ok(Self {
            world,
            commands: CommandQueue::new(),
            paused: false,
            last_stats: TickStats::default(),
            backend: Backend::new(scheduler_config),
            scheduler_config,
            phase_chunks,
        })
    }

    /// Read-only access to the world, for diagnostics and mass accounting.
    #[inline]
    pub fn world(&self) -> &World {
        &self.world
    }

    /// Replaces the world while keeping the scheduler, pause state and backend.
    ///
    /// The command queue and the last stats snapshot are reset because they
    /// refer to the previous world.
    pub fn replace_world(&mut self, world: World) {
        self.phase_chunks = [world.chunks_for_parity(0), world.chunks_for_parity(1)];
        self.world = world;
        self.commands.clear();
        self.last_stats = TickStats::default();
    }

    /// Resizes the world, preserving the overlapping voxel region and the
    /// material registry.
    pub fn resize_world(&mut self, config: WorldConfig) -> Result<(), WorldError> {
        let world = self.world.resized_preserving(config)?;
        self.replace_world(world);
        Ok(())
    }

    /// Rebuilds the demo scene while keeping user-defined materials.
    pub fn reload_demo_scene(&mut self) -> Result<(), WorldError> {
        let config = self.world.config();
        let materials = self.world.materials().clone();
        let world = World::with_demo_scene_and_materials(config, materials)?;
        self.replace_world(world);
        Ok(())
    }

    /// Read-only access to the material registry.
    #[inline]
    pub fn materials(&self) -> &MaterialRegistry {
        self.world.materials()
    }

    /// Registers a new user-defined material.
    #[inline]
    pub fn create_material(
        &mut self,
        definition: MaterialDefinition,
    ) -> Result<Material, MaterialError> {
        self.world.create_material(definition)
    }

    /// Replaces an existing material definition.
    #[inline]
    pub fn update_material(
        &mut self,
        material: Material,
        definition: MaterialDefinition,
    ) -> Result<(), MaterialError> {
        self.world.update_material(material, definition)
    }

    /// Removes a user-defined material and clears its voxels.
    #[inline]
    pub fn remove_material(&mut self, material: Material) -> Result<(), MaterialError> {
        self.world.remove_material(material)
    }

    /// Material for a zero-based slot, ignoring `Empty`.
    ///
    /// Slots follow identifier order, so the built-ins come first and
    /// user-defined materials follow in creation order. Clients use this to map
    /// number keys to materials without hard-coding identifiers.
    pub fn material_slot(&self, slot: usize) -> Option<Material> {
        self.world
            .materials()
            .iter()
            .map(|(material, _)| material)
            .filter(|material| !material.is_empty())
            .nth(slot)
    }

    /// Mutable access to the command queue.
    ///
    /// Game/tool code should prefer [`SandRuntime::push`].
    #[inline]
    pub fn queue(&mut self) -> &mut CommandQueue {
        &mut self.commands
    }

    /// Scheduler configuration selected at construction.
    #[inline]
    pub fn scheduler_config(&self) -> SchedulerConfig {
        self.scheduler_config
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

    /// Runs one simulated tick.
    ///
    /// Commands are applied first, then both checkerboard phases run, their
    /// outboxes are merged deterministically and the buffers are swapped.
    pub fn tick(&mut self) -> TickStats {
        let edits = self.take_edits();
        if self.paused {
            return self.finish_paused(&edits);
        }

        let order = Phase::order(
            self.world.tick_count(),
            self.scheduler_config.alternate_phase_order,
        );
        let world = &mut self.world;
        let backend = &mut self.backend;
        let phase_chunks = &self.phase_chunks;
        let stats = world.tick_with(&edits, |world| {
            run_simulation(world, backend, phase_chunks, order);
        });

        self.last_stats = stats;
        stats
    }

    /// Runs one tick without the sand automaton.
    ///
    /// Useful for tooling, tests and paused-world snapshots. Gameplay should
    /// call [`SandRuntime::tick`].
    pub fn tick_static(&mut self) -> TickStats {
        self.tick_with(|_world| {})
    }

    /// Runs one tick with a custom simulation hook.
    ///
    /// The hook runs after commands are applied and before the buffer swap.
    /// While paused the hook is not called and the tick counter does not
    /// advance, but queued edits are still applied.
    pub fn tick_with<F>(&mut self, simulate: F) -> TickStats
    where
        F: FnOnce(&mut World),
    {
        let edits = self.take_edits();

        let stats = if self.paused {
            self.apply_paused(&edits)
        } else {
            self.world.tick_with(&edits, simulate)
        };

        self.last_stats = stats;
        stats
    }

    fn finish_paused(&mut self, edits: &[WorldCommand]) -> TickStats {
        let stats = self.apply_paused(edits);
        self.last_stats = stats;
        stats
    }

    fn apply_paused(&mut self, edits: &[WorldCommand]) -> TickStats {
        let (commands_applied, changed_voxels) = self.world.apply_commands(edits);
        TickStats {
            tick: self.world.tick_count(),
            commands_applied,
            changed_voxels,
            dirty_chunks: self.world.dirty_chunk_count(),
            active_chunks: self.world.active_chunk_count(),
            ..TickStats::default()
        }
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

fn run_simulation(
    world: &mut World,
    backend: &mut Backend,
    phase_chunks: &[Vec<u32>; 2],
    order: [Phase; 2],
) {
    for phase in order {
        let chunks = match phase {
            Phase::Red => &phase_chunks[0],
            Phase::Black => &phase_chunks[1],
        };
        let scratches = {
            let view: &World = world;
            backend.execute(phase, chunks, |chunk, scratch| {
                view.simulate_chunk(chunk as usize, scratch);
            })
        };
        world.apply_moves(&scratches);
    }
}

impl fmt::Debug for SandRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SandRuntime")
            .field("tick", &self.world.tick_count())
            .field("paused", &self.paused)
            .field("pending_commands", &self.commands.len())
            .field("front_buffer", &self.world.front_buffer())
            .field("worker_threads", &self.scheduler_config.worker_threads)
            .finish()
    }
}

/// Materials the demo adds on top of the built-in `Sand` and `Wall`.
///
/// Together with the built-ins they cover every kernel preset the engine
/// supports today: static, powder, liquid and gas. `Gravel` is a denser powder,
/// so it can displace `Sand`; `Water` is lighter and `Smoke` is the lightest.
fn demo_materials() -> [MaterialDefinition; 3] {
    [
        MaterialDefinition::new(
            "Gravel",
            Rgba8::new(120, 110, 100, 255),
            120,
            MovementKernel::powder(),
        ),
        MaterialDefinition::new(
            "Water",
            Rgba8::new(40, 80, 220, 255),
            60,
            MovementKernel::liquid(),
        ),
        MaterialDefinition::new(
            "Smoke",
            Rgba8::new(180, 180, 180, 255),
            20,
            MovementKernel::gas(),
        ),
    ]
}

/// Registry preloaded with the built-in materials and the demo catalog.
fn demo_material_registry() -> MaterialRegistry {
    let mut materials = MaterialRegistry::new();
    for definition in demo_materials() {
        materials
            .create(definition)
            .expect("demo materials must be valid");
    }
    materials
}

#[cfg(test)]
mod tests {
    use super::*;
    use sand3d_core::{Material, MovementKernel, Rgba8};

    fn small_config() -> WorldConfig {
        WorldConfig::new([16, 16, 16], 8)
    }

    fn small_runtime() -> SandRuntime {
        SandRuntime::new(small_config()).expect("small runtime")
    }

    #[test]
    fn tick_applies_commands_and_advances() {
        let mut runtime = small_runtime();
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

        let stats = runtime.tick_static();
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
        let mut runtime = small_runtime();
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
    fn resize_preserves_content_pause_and_scheduler_partitions() {
        let mut runtime = small_runtime();
        runtime.push(WorldCommand::SetVoxel {
            x: 1,
            y: 2,
            z: 3,
            material: Material::Sand,
        });
        runtime.tick_static();
        runtime.pause();
        runtime.push(WorldCommand::SetVoxel {
            x: 4,
            y: 5,
            z: 6,
            material: Material::Wall,
        });

        runtime
            .resize_world(WorldConfig::new([24, 16, 16], 8))
            .expect("resize must succeed");

        assert!(runtime.is_paused());
        assert_eq!(runtime.world().config().size, [24, 16, 16]);
        assert_eq!(runtime.world().get(1, 2, 3), Material::Sand);
        assert_eq!(runtime.world().get(4, 5, 6), Material::Empty);
        assert_eq!(runtime.pending_commands(), 0);
        assert_eq!(runtime.world().tick_count(), 1);
        assert_eq!(
            runtime.phase_chunks[0].len() + runtime.phase_chunks[1].len(),
            runtime.world().chunk_count()
        );
        assert!(
            runtime.phase_chunks[0]
                .iter()
                .all(|&chunk| runtime.world().chunk_parity(chunk as usize) == Some(0))
        );
        assert!(
            runtime.phase_chunks[1]
                .iter()
                .all(|&chunk| runtime.world().chunk_parity(chunk as usize) == Some(1))
        );
    }

    #[test]
    fn simulation_moves_sand_down_one_layer_per_tick() {
        let mut runtime = small_runtime();
        runtime.push(WorldCommand::SetVoxel {
            x: 2,
            y: 4,
            z: 2,
            material: Material::Sand,
        });

        let stats = runtime.tick();
        assert_eq!(stats.moves_applied, 1);
        assert_eq!(runtime.world().get(2, 3, 2), Material::Sand);
        assert_eq!(runtime.world().get(2, 4, 2), Material::Empty);
        assert_eq!(runtime.world().count_material(Material::Sand), 1);
    }

    #[test]
    fn simulation_conserves_mass_until_rest() {
        let mut runtime = small_runtime();
        runtime.push(WorldCommand::Brush {
            center: [8, 12, 8],
            radius: 3,
            material: Material::Sand,
        });
        runtime.tick();

        let initial = runtime.world().count_material(Material::Sand);
        for _ in 0..64 {
            runtime.tick();
            assert_eq!(runtime.world().count_material(Material::Sand), initial);
        }
    }

    #[test]
    fn phase_chunks_are_derived_from_the_world_config() {
        let runtime = small_runtime();
        assert_eq!(runtime.phase_chunks[0].len(), 4);
        assert_eq!(runtime.phase_chunks[1].len(), 4);
        assert_eq!(
            runtime.phase_chunks[0].len() + runtime.phase_chunks[1].len(),
            8
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_and_single_worker_runtimes_are_deterministic() {
        fn run(worker_threads: usize) -> u64 {
            let config = SchedulerConfig {
                worker_threads,
                alternate_phase_order: true,
            };
            let mut runtime = SandRuntime::with_scheduler(small_config(), config).expect("runtime");
            runtime.push(WorldCommand::Brush {
                center: [8, 12, 8],
                radius: 3,
                material: Material::Sand,
            });
            for _ in 0..48 {
                runtime.tick();
            }
            runtime.world().content_hash()
        }

        assert_eq!(run(1), run(4));
    }

    #[test]
    fn material_slots_follow_identifier_order() {
        let mut runtime = small_runtime();
        assert_eq!(runtime.material_slot(0), Some(Material::Sand));
        assert_eq!(runtime.material_slot(1), Some(Material::Wall));
        assert_eq!(runtime.material_slot(2), None);
        assert!(runtime.material_slot(usize::MAX).is_none());

        let water = runtime
            .create_material(MaterialDefinition::new(
                "Water",
                Rgba8::new(40, 80, 220, 255),
                60,
                MovementKernel::liquid(),
            ))
            .expect("material must be created");

        assert_eq!(runtime.material_slot(2), Some(water));
    }

    #[test]
    fn demo_scene_registers_a_material_for_every_kernel_preset() {
        let runtime = SandRuntime::with_demo_scene(small_config()).expect("demo runtime");
        let names: Vec<&str> = (0..)
            .map_while(|slot| runtime.material_slot(slot))
            .filter_map(|material| {
                runtime
                    .world()
                    .material_definition(material)
                    .map(|definition| definition.name.as_str())
            })
            .collect();

        assert_eq!(names, ["Sand", "Wall", "Gravel", "Water", "Smoke"]);
    }

    #[test]
    fn reload_demo_scene_keeps_custom_materials() {
        let mut runtime = small_runtime();
        let water = runtime
            .create_material(MaterialDefinition::new(
                "Water",
                Rgba8::new(40, 80, 220, 255),
                60,
                MovementKernel::liquid(),
            ))
            .expect("material must be created");
        runtime.push(WorldCommand::SetVoxel {
            x: 1,
            y: 1,
            z: 1,
            material: water,
        });
        runtime.tick();

        runtime.reload_demo_scene().expect("reload must succeed");

        assert!(runtime.materials().contains(water));
        assert_eq!(
            runtime.world().material_color(water),
            Rgba8::new(40, 80, 220, 255)
        );
        assert_eq!(runtime.world().count_material(water), 0);
        assert!(runtime.world().count_material(Material::Sand) > 0);
    }

    #[test]
    fn remove_material_clears_voxels_through_the_runtime() {
        let mut runtime = small_runtime();
        let water = runtime
            .create_material(MaterialDefinition::new(
                "Water",
                Rgba8::new(40, 80, 220, 255),
                60,
                MovementKernel::liquid(),
            ))
            .expect("material must be created");
        runtime.push(WorldCommand::SetVoxel {
            x: 2,
            y: 2,
            z: 2,
            material: water,
        });
        runtime.tick();
        assert_eq!(runtime.world().count_material(water), 1);

        runtime
            .remove_material(water)
            .expect("removal must succeed");

        assert!(!runtime.materials().contains(water));
        assert_eq!(runtime.world().count_material(water), 0);
        assert_eq!(runtime.world().get(2, 2, 2), Material::Empty);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn custom_materials_are_deterministic_across_worker_counts() {
        fn run(worker_threads: usize) -> u64 {
            let config = SchedulerConfig {
                worker_threads,
                alternate_phase_order: true,
            };
            let mut runtime = SandRuntime::with_scheduler(small_config(), config).expect("runtime");
            let water = runtime
                .create_material(MaterialDefinition::new(
                    "Water",
                    Rgba8::new(40, 80, 220, 255),
                    60,
                    MovementKernel::liquid(),
                ))
                .expect("material must be created");
            let smoke = runtime
                .create_material(MaterialDefinition::new(
                    "Smoke",
                    Rgba8::new(180, 180, 180, 255),
                    20,
                    MovementKernel::gas(),
                ))
                .expect("material must be created");
            runtime.push(WorldCommand::Brush {
                center: [8, 10, 8],
                radius: 3,
                material: water,
            });
            runtime.push(WorldCommand::Brush {
                center: [8, 12, 8],
                radius: 2,
                material: Material::Sand,
            });
            runtime.push(WorldCommand::Brush {
                center: [8, 3, 8],
                radius: 2,
                material: smoke,
            });
            for _ in 0..48 {
                runtime.tick();
            }
            runtime.world().content_hash()
        }

        assert_eq!(run(1), run(4));
    }

    #[test]
    fn tick_with_runs_the_simulation_hook_once() {
        use std::sync::atomic::{AtomicU32, Ordering};

        let calls = AtomicU32::new(0);
        let mut runtime = small_runtime();
        let stats = runtime.tick_with(|_world| {
            calls.fetch_add(1, Ordering::Relaxed);
        });

        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(stats.tick, 1);
        assert_eq!(runtime.world().tick_count(), 1);
    }

    #[test]
    fn paused_tick_does_not_run_the_simulation_hook() {
        let mut runtime = small_runtime();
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
        use crate::scheduler::{ChunkScheduler, Phase};
        use std::sync::atomic::{AtomicU32, Ordering};

        let mut runtime = small_runtime();
        let mut scheduler = NativeScheduler::new(4);
        let visits = AtomicU32::new(0);

        let stats = runtime.tick_with(|world| {
            for phase in [Phase::Red, Phase::Black] {
                let parity = match phase {
                    Phase::Red => 0,
                    Phase::Black => 1,
                };
                let chunks = world.chunks_for_parity(parity);
                scheduler.execute(phase, &chunks, |_chunk, _scratch| {
                    visits.fetch_add(1, Ordering::Relaxed);
                });
            }
        });

        assert_eq!(stats.tick, 1);
        assert_eq!(visits.load(Ordering::Relaxed), 8);
    }
}
