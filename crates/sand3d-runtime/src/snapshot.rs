/// Read-only description of a completed simulation frame.
///
/// The renderer consumes a snapshot; it never mutates the simulation buffers.
/// Phase 1 only exposes the tick metadata. Buffer ownership and frame handoff
/// are added together with the simulation in Phase 2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameSnapshot {
    pub tick: u64,
    pub front_buffer: u8,
}
