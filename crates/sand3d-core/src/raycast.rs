//! Voxel DDA raycast for picking and tool placement.
//!
//! Uses the Amanatides-Woo traversal over the world grid. It is allocation-free
//! and independent from rendering/camera code so both native and web clients can
//! share it.

use crate::world::World;

/// Result of a voxel raycast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RaycastHit {
    /// Solid voxel that was hit.
    pub voxel: [u32; 3],
    /// Last empty voxel before the hit, useful for placing a block against a face.
    /// `None` when the ray starts inside a solid voxel.
    pub previous: Option<[u32; 3]>,
    /// Outward normal of the face that was entered.
    pub normal: [i32; 3],
    /// Squared distance in world units from origin to hit point, scaled by 1e6 is not used;
    /// distance is reported as integer millivoxels from entry t for ordering/debug.
    pub distance_milli: u32,
}

/// Casts a ray through the voxel world and returns the first solid voxel hit.
///
/// `origin` and `dir` are in world voxel coordinates. `dir` does not need to be
/// normalized. `max_distance` is in world units.
pub fn raycast(
    world: &World,
    origin: [f32; 3],
    dir: [f32; 3],
    max_distance: f32,
) -> Option<RaycastHit> {
    let len2 = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
    if len2 <= 1e-12 || !max_distance.is_finite() || max_distance <= 0.0 {
        return None;
    }
    let inv_len = len2.sqrt().recip();
    let dir = [dir[0] * inv_len, dir[1] * inv_len, dir[2] * inv_len];
    let origin = [
        if origin[0].is_finite() {
            origin[0]
        } else {
            return None;
        },
        if origin[1].is_finite() {
            origin[1]
        } else {
            return None;
        },
        if origin[2].is_finite() {
            origin[2]
        } else {
            return None;
        },
    ];

    let size = world.config().size;
    let max = [size[0] as f32, size[1] as f32, size[2] as f32];

    let (mut t, t_exit) = match ray_aabb(origin, dir, [0.0, 0.0, 0.0], max) {
        Some(range) => range,
        None => return None,
    };
    let t_start = t.max(0.0);
    let t_limit = t_exit.min(max_distance);
    if t_start > t_limit {
        return None;
    }

    // Nudge slightly inside to avoid precision issues at boundaries.
    let eps = 1e-4;
    let p = [
        origin[0] + dir[0] * (t_start + eps),
        origin[1] + dir[1] * (t_start + eps),
        origin[2] + dir[2] * (t_start + eps),
    ];

    let mut voxel = [
        p[0].floor().clamp(0.0, max[0] - 1.0) as i32,
        p[1].floor().clamp(0.0, max[1] - 1.0) as i32,
        p[2].floor().clamp(0.0, max[2] - 1.0) as i32,
    ];

    let step = [
        if dir[0] > 0.0 {
            1
        } else if dir[0] < 0.0 {
            -1
        } else {
            0
        },
        if dir[1] > 0.0 {
            1
        } else if dir[1] < 0.0 {
            -1
        } else {
            0
        },
        if dir[2] > 0.0 {
            1
        } else if dir[2] < 0.0 {
            -1
        } else {
            0
        },
    ];

    let mut t_max = [f32::INFINITY; 3];
    let mut t_delta = [f32::INFINITY; 3];
    for axis in 0..3 {
        if step[axis] == 0 {
            continue;
        }
        let boundary = if step[axis] > 0 {
            (voxel[axis] + 1) as f32
        } else {
            voxel[axis] as f32
        };
        t_max[axis] = (boundary - origin[axis]) / dir[axis];
        t_delta[axis] = (step[axis] as f32 / dir[axis]).abs();
    }

    let mut previous: Option<[u32; 3]> = None;
    let mut normal = [0i32; 3];
    t = t_start;

    // Max steps: enough to cross the whole diagonal.
    let max_steps = (size[0] + size[1] + size[2]) as usize + 4;
    for _ in 0..max_steps {
        if voxel[0] < 0
            || voxel[1] < 0
            || voxel[2] < 0
            || voxel[0] >= size[0] as i32
            || voxel[1] >= size[1] as i32
            || voxel[2] >= size[2] as i32
        {
            return None;
        }
        let mat = world.get(voxel[0] as usize, voxel[1] as usize, voxel[2] as usize);
        if mat.is_solid() {
            return Some(RaycastHit {
                voxel: [voxel[0] as u32, voxel[1] as u32, voxel[2] as u32],
                previous,
                normal,
                distance_milli: (t.max(0.0) * 1000.0).min(u32::MAX as f32) as u32,
            });
        }

        previous = Some([voxel[0] as u32, voxel[1] as u32, voxel[2] as u32]);

        // Advance to next voxel boundary.
        let axis = if t_max[0] <= t_max[1] && t_max[0] <= t_max[2] {
            0
        } else if t_max[1] <= t_max[2] {
            1
        } else {
            2
        };
        voxel[axis] += step[axis];
        t = t_max[axis];
        if t > t_limit + eps {
            return None;
        }
        t_max[axis] += t_delta[axis];
        normal = [0, 0, 0];
        normal[axis] = -step[axis];
    }

    None
}

fn ray_aabb(origin: [f32; 3], dir: [f32; 3], min: [f32; 3], max: [f32; 3]) -> Option<(f32, f32)> {
    let mut tmin = f32::NEG_INFINITY;
    let mut tmax = f32::INFINITY;
    for axis in 0..3 {
        let o = origin[axis];
        let d = dir[axis];
        let min_a = min[axis];
        let max_a = max[axis];
        if d.abs() < 1e-8 {
            if o < min_a || o > max_a {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t1 = (min_a - o) * inv;
            let mut t2 = (max_a - o) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some((tmin, tmax))
}
