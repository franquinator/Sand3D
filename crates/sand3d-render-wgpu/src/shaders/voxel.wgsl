struct CameraUniform {
    view_proj: mat4x4<f32>,
};

struct GpuFace {
    center: vec3<f32>,
    _pad0: f32,
    normal: vec3<f32>,
    _pad1: f32,
    color: vec4<f32>,
    ao: f32,
    material: u32,
    _pad2: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) ao: f32,
};

@group(0) @binding(0) var<uniform> camera: CameraUniform;
@group(1) @binding(0) var<storage, read> faces: array<GpuFace>;

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance_index: u32,
) -> VertexOutput {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, -0.5),
        vec2<f32>(0.5, -0.5),
        vec2<f32>(0.5, 0.5),
        vec2<f32>(-0.5, -0.5),
        vec2<f32>(0.5, 0.5),
        vec2<f32>(-0.5, 0.5),
    );

    let face = faces[instance_index];
    let n = normalize(face.normal);
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(n.y) > 0.999);
    let tangent = normalize(cross(up, n));
    let bitangent = cross(n, tangent);
    let uv = corners[vertex_index];
    let world_pos = face.center + tangent * uv.x + bitangent * uv.y;

    var out: VertexOutput;
    out.position = camera.view_proj * vec4<f32>(world_pos, 1.0);
    out.color = face.color;
    out.normal = n;
    out.ao = face.ao;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let light_dir = normalize(vec3<f32>(0.35, 0.82, 0.45));
    let diffuse = max(dot(normalize(in.normal), light_dir), 0.0);
    let lighting = 0.28 + 0.72 * diffuse;
    let rgb = in.color.rgb * lighting * in.ao;
    return vec4<f32>(rgb, in.color.a);
}
