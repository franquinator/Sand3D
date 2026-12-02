/// Read-only description of a completed simulation frame.
///
/// The renderer consumes a snapshot; it never mutates the simulation buffers.
/// It reads `tick` for ordering, `front_buffer` to know which physical buffer is
/// safe to read, and the dirty/active counts to decide what to remesh or
/// simulate next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameSnapshot {
    pub tick: u64,
    pub front_buffer: u8,
    pub dirty_chunks: u32,
    pub active_chunks: u32,
}
