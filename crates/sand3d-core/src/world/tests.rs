use crate::chunk::ChunkMeta;
use crate::command::WorldCommand;
use crate::config::WorldConfig;
use crate::material::Material;
use crate::simulation::ChunkScratch;
use crate::voxel::FIELD_COUNT;

use super::*;

fn small_config() -> WorldConfig {
    WorldConfig::new([16, 16, 16], 8)
}

fn small_world() -> World {
    World::new(small_config()).expect("small world must be valid")
}

#[test]
fn new_world_is_empty_and_metadata_is_sized() {
    let world = small_world();
    assert_eq!(world.volume(), 16 * 16 * 16);
    assert_eq!(world.chunk_count(), 8);
    assert_eq!(world.chunk_size(), 8);
    assert_eq!(world.front_buffer(), 0);
    assert_eq!(world.tick_count(), 0);
    assert_eq!(world.count_material(Material::Empty), world.volume() as u64);
    assert_eq!(world.buffer_bytes(), world.volume() * FIELD_COUNT);
    assert_eq!(world.chunk_payload_bytes(), 6 * 8 * 8 * 8);
    for chunk in 0..world.chunk_count() {
        let meta = world.chunk_meta(chunk).unwrap();
        assert!(!meta.is_dirty());
        assert!(!meta.is_active());
    }
}

#[test]
fn out_of_bounds_reads_and_writes_are_safe() {
    let mut world = small_world();
    assert_eq!(world.get(16, 0, 0), Material::Empty);
    assert_eq!(world.get_checked(0, 16, 0), None);
    assert_eq!(world.get_checked(0, 0, 16), None);
    assert_eq!(world.linear_index(16, 0, 0), None);
    assert_eq!(world.chunk_of(16, 0, 0), None);
    assert!(!world.set(16, 0, 0, Material::Sand));
    assert!(!world.set(0, 0, 16, Material::Sand));
    assert_eq!(world.count_material(Material::Sand), 0);
}

#[test]
fn set_writes_both_buffers_and_marks_dirty() {
    let mut world = small_world();
    assert!(world.set(3, 4, 5, Material::Sand));
    // Repeating the same write is a no-op.
    assert!(!world.set(3, 4, 5, Material::Sand));

    assert_eq!(world.get(3, 4, 5), Material::Sand);
    let index = world.linear_index(3, 4, 5).unwrap();
    assert_eq!(world.back().material(index), Material::Sand);

    let chunk = world.chunk_of(3, 4, 5).unwrap();
    assert!(world.chunk_meta(chunk).unwrap().is_dirty());
    assert!(world.chunk_meta(chunk).unwrap().is_active());
    assert_eq!(world.dirty_chunk_count(), 1);
    assert!(world.active_chunk_count() >= 1);
}

#[test]
fn resize_preserves_overlapping_region() {
    let mut world = small_world();
    world.set(1, 2, 3, Material::Sand);
    world.set(14, 14, 14, Material::Wall);

    let grown = world
        .resized_preserving(WorldConfig::new([24, 16, 16], 8))
        .expect("grown world must be valid");
    assert_eq!(grown.config().size, [24, 16, 16]);
    assert_eq!(grown.get(1, 2, 3), Material::Sand);
    assert_eq!(grown.get(14, 14, 14), Material::Wall);
    assert_eq!(grown.count_material(Material::Sand), 1);
    assert_eq!(grown.count_material(Material::Wall), 1);
    assert!(grown.active_chunk_count() > 0);

    let shrunk = world
        .resized_preserving(WorldConfig::new([8, 8, 8], 8))
        .expect("shrunk world must be valid");
    assert_eq!(shrunk.config().size, [8, 8, 8]);
    assert_eq!(shrunk.get(1, 2, 3), Material::Sand);
    assert_eq!(shrunk.get(14, 14, 14), Material::Empty);
    assert_eq!(shrunk.count_material(Material::Sand), 1);
    assert_eq!(shrunk.count_material(Material::Wall), 0);
}

#[test]
fn swap_swaps_buffer_handles_not_contents() {
    let mut world = small_world();
    let front_ptr = world.front.material.as_ptr();
    let back_ptr = world.back.material.as_ptr();

    world.swap_buffers();

    assert_eq!(world.front.material.as_ptr(), back_ptr);
    assert_eq!(world.back.material.as_ptr(), front_ptr);
    assert_eq!(world.front_buffer(), 1);
    assert_eq!(world.volume(), 16 * 16 * 16);
}

#[test]
fn resync_copies_only_dirty_chunks() {
    let mut world = small_world();
    // Chunks 0 and 1 along X are dirtied by these writes.
    world.set(1, 1, 1, Material::Sand);
    world.set(9, 1, 1, Material::Wall);
    assert_eq!(world.dirty_chunk_count(), 2);

    // Corrupt the back buffer of a dirty chunk and of a clean chunk.
    let dirty_index = world.linear_index(1, 1, 1).unwrap();
    let clean_index = world.linear_index(1, 1, 9).unwrap();
    world.back.set_material(dirty_index, Material::Empty);
    world.back.set_material(clean_index, Material::Wall);

    let resync = world.resync_dirty();
    assert_eq!(resync.chunks, 2);
    assert_eq!(resync.bytes, 2 * world.chunk_payload_bytes() as u64);

    // Dirty chunk was restored from the front buffer.
    assert_eq!(world.back.material(dirty_index), Material::Sand);
    // Clean chunk was intentionally not touched.
    assert_eq!(world.back.material(clean_index), Material::Wall);
    assert_eq!(world.dirty_chunk_count(), 0);
}

#[test]
fn brush_writes_a_sphere() {
    let mut world = small_world();
    let written = world.apply_command(&WorldCommand::Brush {
        center: [8, 8, 8],
        radius: 1,
        material: Material::Sand,
    });
    // A radius-1 sphere is the centre plus its six face neighbours.
    assert_eq!(written, 7);
    assert_eq!(world.count_material(Material::Sand), 7);
    assert_eq!(world.get(8, 8, 8), Material::Sand);
    assert_eq!(world.get(9, 8, 8), Material::Sand);
    assert_eq!(world.get(10, 8, 8), Material::Empty);
}

#[test]
fn brush_radius_zero_writes_one_voxel_and_clips_at_borders() {
    let mut world = small_world();
    assert_eq!(
        world.apply_command(&WorldCommand::Brush {
            center: [0, 0, 0],
            radius: 0,
            material: Material::Wall,
        }),
        1
    );
    assert_eq!(world.get(0, 0, 0), Material::Wall);
    assert_eq!(world.count_material(Material::Wall), 1);
}

#[test]
fn clear_command_empties_world_and_flags() {
    let mut world = World::with_demo_scene(small_config()).unwrap();
    let sand_before = world.count_material(Material::Sand);
    let wall_before = world.count_material(Material::Wall);
    assert!(sand_before > 0);
    assert!(wall_before > 0);

    let changed = world.apply_command(&WorldCommand::Clear);
    assert_eq!(changed, sand_before + wall_before);
    assert_eq!(world.count_material(Material::Empty), world.volume() as u64);
    assert_eq!(world.dirty_chunk_count(), 0);
    assert_eq!(world.active_chunk_count(), 0);

    // Both buffers are empty, so the next tick needs no resync.
    let stats = world.tick(&[]);
    assert_eq!(stats.resynced_chunks, 0);
}

#[test]
fn demo_scene_mass_is_conserved_across_ticks() {
    let mut world = World::with_demo_scene(small_config()).unwrap();
    let sand_before = world.count_material(Material::Sand);
    let wall_before = world.count_material(Material::Wall);
    assert!(sand_before > 0);

    for _ in 0..120 {
        let stats = world.tick(&[]);
        assert_eq!(stats.changed_voxels, 0);
        assert_eq!(stats.dirty_chunks, 0);
        assert_eq!(stats.resynced_chunks, 0);
    }

    assert_eq!(world.count_material(Material::Sand), sand_before);
    assert_eq!(world.count_material(Material::Wall), wall_before);
    assert_eq!(world.tick_count(), 120);
}

#[test]
fn double_buffers_match_after_demo_ticks() {
    let mut world = World::with_demo_scene(small_config()).unwrap();
    for _ in 0..8 {
        world.tick(&[]);
    }
    for index in 0..world.volume() {
        assert_eq!(
            world.front().materials()[index],
            world.back().materials()[index],
            "front/back mismatch at {index}"
        );
    }
}

#[test]
fn simulated_back_buffer_write_is_committed_and_resynced() {
    let mut world = small_world();
    assert!(world.set(4, 4, 4, Material::Sand));

    let source = world.linear_index(4, 4, 4).unwrap();
    let target = world.linear_index(4, 3, 4).unwrap();
    let source_chunk = world.chunk_of(4, 4, 4).unwrap();

    // Simulate one falling step inside the tick hook.
    let stats = world.tick_with(&[], |world| {
        world.back_mut().set_material(source, Material::Empty);
        world.back_mut().set_material(target, Material::Sand);
        world.mark_chunk_dirty(source_chunk);
    });

    assert_eq!(stats.dirty_chunks, 1);
    assert_eq!(world.get(4, 4, 4), Material::Empty);
    assert_eq!(world.get(4, 3, 4), Material::Sand);
    assert_eq!(world.count_material(Material::Sand), 1);

    // The next tick resynchronises the chunk from front to back.
    let stats = world.tick(&[]);
    assert_eq!(stats.resynced_chunks, 1);
    assert_eq!(stats.resynced_bytes, world.chunk_payload_bytes() as u64);
    assert_eq!(world.back().material(target), Material::Sand);
    assert_eq!(world.count_material(Material::Sand), 1);
}

#[test]
fn dirty_chunks_are_reported_then_cleared_at_next_tick_start() {
    let mut world = small_world();
    let edits = [
        WorldCommand::SetVoxel {
            x: 0,
            y: 0,
            z: 0,
            material: Material::Wall,
        },
        WorldCommand::SetVoxel {
            x: 8,
            y: 0,
            z: 0,
            material: Material::Wall,
        },
    ];

    let stats = world.tick(&edits);
    assert_eq!(stats.dirty_chunks, 2, "renderer sees this tick's changes");
    assert_eq!(stats.resynced_chunks, 0, "first tick has nothing to resync");
    assert_eq!(world.dirty_chunk_count(), 2);

    let stats = world.tick(&[]);
    assert_eq!(stats.resynced_chunks, 2, "previous changes were resynced");
    assert_eq!(stats.dirty_chunks, 0);
    assert_eq!(world.dirty_chunk_count(), 0);
}

#[test]
fn default_world_matches_canonical_layout() {
    let world = World::new(WorldConfig::DEFAULT).unwrap();
    assert_eq!(world.volume(), crate::config::WORLD_VOLUME);
    assert_eq!(world.chunk_count(), crate::config::CHUNK_COUNT);
    assert_eq!(world.buffer_bytes(), crate::layout::BUFFER_BYTES);
    assert_eq!(
        core::mem::size_of::<ChunkMeta>(),
        crate::layout::CHUNK_META_STRIDE
    );
}

#[test]
fn world_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<World>();
}

fn run_automaton_tick(world: &mut World, reverse: bool) {
    world.tick_with(&[], |world| {
        for parity in [0u8, 1] {
            let mut chunks = world.chunks_for_parity(parity);
            if reverse {
                chunks.reverse();
            }
            let mut scratch = ChunkScratch::new();
            for chunk in chunks {
                world.simulate_chunk(chunk as usize, &mut scratch);
            }
            world.apply_moves(&[scratch]);
        }
    });
}

#[test]
fn sand_falls_one_voxel_per_tick() {
    let mut world = small_world();
    assert!(world.set(2, 4, 2, Material::Sand));

    run_automaton_tick(&mut world, false);
    assert_eq!(world.get(2, 4, 2), Material::Empty);
    assert_eq!(world.get(2, 3, 2), Material::Sand);
    assert_eq!(world.count_material(Material::Sand), 1);

    run_automaton_tick(&mut world, false);
    assert_eq!(world.get(2, 2, 2), Material::Sand);
}

#[test]
fn sand_rests_on_a_wall_floor_without_disappearing() {
    let mut world = small_world();
    for z in 0..16 {
        for x in 0..16 {
            world.set(x, 0, z, Material::Wall);
        }
    }
    for y in 1..=6 {
        world.set(5, y, 5, Material::Sand);
    }

    for _ in 0..32 {
        run_automaton_tick(&mut world, false);
    }

    assert_eq!(world.count_material(Material::Sand), 6);
    assert_eq!(world.get(5, 1, 5), Material::Sand);
}

#[test]
fn conflicting_diagonals_choose_the_lowest_source() {
    let mut world = small_world();
    // Both sources fall diagonally into (2, 4, 2); the cells below them
    // are blocked so the horizontal preference matters.
    assert!(world.set(1, 4, 2, Material::Wall));
    assert!(world.set(3, 4, 2, Material::Wall));
    assert!(world.set(4, 4, 2, Material::Wall));
    assert!(world.set(1, 5, 2, Material::Sand));
    assert!(world.set(3, 5, 2, Material::Sand));

    run_automaton_tick(&mut world, false);

    assert_eq!(world.count_material(Material::Sand), 2);
    assert_eq!(world.get(2, 4, 2), Material::Sand);
    assert_eq!(world.get(1, 5, 2), Material::Empty, "lowest index wins");
    assert_eq!(world.get(3, 5, 2), Material::Sand);
}

#[test]
fn diagonal_move_crosses_a_chunk_boundary() {
    let mut world = small_world();
    // Source in chunk 0 at x = 7, target in the next chunk at x = 8.
    assert!(world.set(7, 0, 1, Material::Wall));
    assert!(world.set(7, 1, 1, Material::Sand));

    let source_chunk = world.chunk_of(7, 1, 1).unwrap();
    let target_chunk = world.chunk_of(8, 0, 1).unwrap();
    assert_ne!(source_chunk, target_chunk);

    run_automaton_tick(&mut world, false);

    assert_eq!(world.get(7, 1, 1), Material::Empty);
    assert_eq!(world.get(8, 0, 1), Material::Sand);
    assert!(world.chunk_meta(source_chunk).unwrap().is_dirty());
    assert!(world.chunk_meta(target_chunk).unwrap().is_dirty());
    // Sand rests on floor: chunk should sleep.
    assert!(!world.chunk_meta(target_chunk).unwrap().is_active());
}

#[test]
fn merge_order_does_not_change_the_result() {
    fn run(reverse: bool) -> u64 {
        let mut world = small_world();
        for z in 0..16 {
            for x in 0..16 {
                world.set(x, 0, z, Material::Wall);
            }
        }
        for y in 1..=4 {
            for z in 5..11 {
                for x in 5..11 {
                    world.set(x, y, z, Material::Sand);
                }
            }
        }
        for _ in 0..16 {
            run_automaton_tick(&mut world, reverse);
        }
        world.content_hash()
    }

    assert_eq!(run(false), run(true));
}

#[test]
fn stale_active_chunks_are_cleared_after_scanning() {
    let mut world = small_world();
    assert!(world.set(1, 1, 1, Material::Sand));
    assert!(world.is_chunk_active(0));

    // Directly remove the sand from both buffers without clearing the flag.
    let index = world.linear_index(1, 1, 1).unwrap();
    world.front.set_material(index, Material::Empty);
    world.back.set_material(index, Material::Empty);
    assert!(world.is_chunk_active(0));

    run_automaton_tick(&mut world, false);
    assert!(!world.is_chunk_active(0));
}
