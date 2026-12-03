use bytemuck::{Pod, Zeroable};
use sand3d_core::{Material, World};

/// One visible face proposed by the mesher.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    /// Center of the face in world coordinates.
    pub center: glam::Vec3,
    /// Outward normal of the face.
    pub normal: glam::Vec3,
    /// Flat RGBA color used by the fragment shader.
    pub color: glam::Vec4,
    /// Ambient occlusion factor in the `0.0..=1.0` range.
    pub ao: f32,
    /// Material identifier mirrored from `sand3d_core::Material`.
    pub material: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct GpuFace {
    center: [f32; 3],
    _pad0: f32,
    normal: [f32; 3],
    _pad1: f32,
    color: [f32; 4],
    ao: f32,
    material: u32,
    _pad2: [f32; 2],
}

impl GpuFace {
    fn from_face(face: &Face) -> Self {
        Self {
            center: face.center.to_array(),
            _pad0: 0.0,
            normal: face.normal.to_array(),
            _pad1: 0.0,
            color: face.color.to_array(),
            ao: face.ao,
            material: face.material,
            _pad2: [0.0, 0.0],
        }
    }
}

pub(crate) fn rebuild_chunk_faces(world: &World, chunk: usize, out: &mut Vec<GpuFace>) {
    out.clear();
    let Some((cx, cy, cz)) = world.chunk_coords(chunk) else {
        return;
    };
    let chunk_size = world.chunk_size();
    let x0 = cx * chunk_size;
    let y0 = cy * chunk_size;
    let z0 = cz * chunk_size;
    let [world_w, world_h, world_d] = world.config().size;

    for local_z in 0..chunk_size {
        for local_y in 0..chunk_size {
            for local_x in 0..chunk_size {
                let x = x0 + local_x;
                let y = y0 + local_y;
                let z = z0 + local_z;
                let Some(material) = world.get_checked(x, y, z) else {
                    continue;
                };
                if material == Material::Empty {
                    continue;
                }
                let color = material_color(material);
                push_face_if_visible(
                    world, out, x, y, z, world_w, world_h, world_d, 1, 0, 0, color, material,
                );
                push_face_if_visible(
                    world, out, x, y, z, world_w, world_h, world_d, -1, 0, 0, color, material,
                );
                push_face_if_visible(
                    world, out, x, y, z, world_w, world_h, world_d, 0, 1, 0, color, material,
                );
                push_face_if_visible(
                    world, out, x, y, z, world_w, world_h, world_d, 0, -1, 0, color, material,
                );
                push_face_if_visible(
                    world, out, x, y, z, world_w, world_h, world_d, 0, 0, 1, color, material,
                );
                push_face_if_visible(
                    world, out, x, y, z, world_w, world_h, world_d, 0, 0, -1, color, material,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_face_if_visible(
    world: &World,
    out: &mut Vec<GpuFace>,
    x: usize,
    y: usize,
    z: usize,
    world_w: u32,
    world_h: u32,
    world_d: u32,
    dx: i32,
    dy: i32,
    dz: i32,
    color: glam::Vec4,
    material: Material,
) {
    let nx = x as i32 + dx;
    let ny = y as i32 + dy;
    let nz = z as i32 + dz;
    let neighbor_empty = if nx < 0
        || ny < 0
        || nz < 0
        || nx >= world_w as i32
        || ny >= world_h as i32
        || nz >= world_d as i32
    {
        true
    } else {
        world.get(nx as usize, ny as usize, nz as usize) == Material::Empty
    };

    if !neighbor_empty {
        return;
    }

    let normal = glam::Vec3::new(dx as f32, dy as f32, dz as f32);
    let center = glam::Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5) + normal * 0.5;
    let ao = face_ao(world, x, y, z, dx, dy, dz, world_w, world_h, world_d);
    out.push(GpuFace::from_face(&Face {
        center,
        normal,
        color,
        ao,
        material: material as u32,
    }));
}

fn material_color(material: Material) -> glam::Vec4 {
    match material {
        Material::Empty => glam::Vec4::ZERO,
        Material::Sand => glam::Vec4::new(0.90, 0.78, 0.45, 1.0),
        Material::Wall => glam::Vec4::new(0.45, 0.46, 0.50, 1.0),
    }
}

#[allow(clippy::too_many_arguments)]
fn face_ao(
    world: &World,
    x: usize,
    y: usize,
    z: usize,
    dx: i32,
    dy: i32,
    dz: i32,
    world_w: u32,
    world_h: u32,
    world_d: u32,
) -> f32 {
    let (u, v) = face_tangents(dx, dy, dz);
    let mut occluded = 0u32;
    for du in [-1i32, 1] {
        for dv in [-1i32, 1] {
            let sx = x as i32 + dx + u.0 * du + v.0 * dv;
            let sy = y as i32 + dy + u.1 * du + v.1 * dv;
            let sz = z as i32 + dz + u.2 * du + v.2 * dv;
            if is_solid(world, sx, sy, sz, world_w, world_h, world_d) {
                occluded += 1;
            }
        }
    }
    match occluded {
        0 => 1.0,
        1 => 0.82,
        2 => 0.68,
        _ => 0.55,
    }
}

fn face_tangents(dx: i32, dy: i32, _dz: i32) -> ((i32, i32, i32), (i32, i32, i32)) {
    if dx != 0 {
        ((0, 1, 0), (0, 0, 1))
    } else if dy != 0 {
        ((1, 0, 0), (0, 0, 1))
    } else {
        ((1, 0, 0), (0, 1, 0))
    }
}

fn is_solid(world: &World, x: i32, y: i32, z: i32, w: u32, h: u32, d: u32) -> bool {
    if x < 0 || y < 0 || z < 0 || x >= w as i32 || y >= h as i32 || z >= d as i32 {
        return false;
    }
    world.get(x as usize, y as usize, z as usize) != Material::Empty
}
