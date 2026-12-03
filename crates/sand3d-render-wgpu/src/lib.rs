//! WGPU renderer for Sand3D.
//!
//! The renderer is intentionally independent from `winit`: the application
//! creates the surface, adapter, device and queue, then hands them to this
//! crate. Phase 5 renders instanced visible voxel faces on top of that
//! bootstrap.
//!
//! The renderer owns the surface and the GPU objects it needs, but it does not
//! own a window or an event loop. That keeps it reusable from a game that has
//! its own render graph.

use std::fmt;

use bytemuck::{Pod, Zeroable};
use sand3d_core::{Material, World, WorldConfig};

/// Renderer creation and frame errors.
#[derive(Debug)]
pub enum RendererError {
    /// No adapter could present to the configured surface.
    NoSuitableAdapter(String),
    /// The GPU device or queue could not be created.
    Device(String),
    /// The adapter reported no usable surface format, alpha mode or present mode.
    InvalidSurface(String),
    /// The surface returned a validation error while acquiring a frame.
    Surface(String),
    /// The instanced voxel pipeline could not be created.
    PipelineCreation(String),
}

impl fmt::Display for RendererError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuitableAdapter(msg) => write!(f, "no suitable GPU adapter: {msg}"),
            Self::Device(msg) => write!(f, "GPU device request failed: {msg}"),
            Self::InvalidSurface(msg) => write!(f, "invalid surface configuration: {msg}"),
            Self::Surface(msg) => write!(f, "surface error: {msg}"),
            Self::PipelineCreation(msg) => write!(f, "voxel pipeline creation failed: {msg}"),
        }
    }
}

impl std::error::Error for RendererError {}

/// Camera state for the orbital sand renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// View matrix in column-major `mat4<f32>` layout.
    pub view_matrix: glam::Mat4,
    /// Projection matrix in column-major `mat4<f32>` layout.
    pub proj_matrix: glam::Mat4,
    /// Vertical field of view in radians.
    fov_y: f32,
    /// Aspect ratio used by the current projection.
    aspect: f32,
}

impl Camera {
    /// Creates an orbital camera looking at a target.
    pub fn look_at(eye: glam::Vec3, target: glam::Vec3, up: glam::Vec3, fov_y: f32) -> Self {
        let view = glam::camera::rh::view::look_at_mat4(eye, target, up);
        let proj = glam::camera::rh::proj::directx::perspective(fov_y, 1.0, 0.1, 1024.0);
        Self {
            view_matrix: view,
            proj_matrix: proj,
            fov_y,
            aspect: 1.0,
        }
    }

    /// Updates the projection for the current surface size and returns the camera.
    pub fn perspective(mut self, width: u32, height: u32) -> Self {
        self.aspect = width.max(1) as f32 / height.max(1) as f32;
        self.proj_matrix =
            glam::camera::rh::proj::directx::perspective(self.fov_y, self.aspect, 0.1, 1024.0);
        self
    }

    /// Returns the combined view-projection matrix.
    pub fn view_proj(&self) -> glam::Mat4 {
        self.proj_matrix * self.view_matrix
    }
}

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

/// Statistics of one rendered frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    /// Number of instanced faces submitted in the last render.
    pub face_count: u32,
    /// Number of chunks remeshed during this render.
    pub rebuilt_chunks: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
}

impl CameraUniform {
    fn from_camera(camera: &Camera) -> Self {
        Self {
            view_proj: camera.view_proj().to_cols_array_2d(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct GpuFace {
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

/// Instanced visible-face renderer.
pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    clear_color: wgpu::Color,
    needs_reconfigure: bool,
    pipeline: wgpu::RenderPipeline,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    face_buffer: wgpu::Buffer,
    face_capacity: usize,
    face_bind_group_layout: wgpu::BindGroupLayout,
    face_bind_group: wgpu::BindGroup,
    depth_view: wgpu::TextureView,
    chunk_faces: Vec<Vec<GpuFace>>,
    chunk_generation: Vec<u32>,
    cached_config: Option<WorldConfig>,
    total_face_count: usize,
}

impl Renderer {
    pub fn new(
        surface: wgpu::Surface<'static>,
        adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        width: u32,
        height: u32,
    ) -> Result<Self, RendererError> {
        let capabilities = surface.get_capabilities(adapter);

        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(|format| format.is_srgb())
            .or_else(|| capabilities.formats.first().copied())
            .ok_or_else(|| {
                RendererError::InvalidSurface(
                    "the adapter exposes no supported surface format".to_owned(),
                )
            })?;

        let present_mode = capabilities
            .present_modes
            .iter()
            .copied()
            .find(|mode| *mode == wgpu::PresentMode::AutoVsync)
            .or_else(|| capabilities.present_modes.first().copied())
            .unwrap_or(wgpu::PresentMode::Fifo);

        let alpha_mode = capabilities
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: width.max(1),
            height: height.max(1),
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };

        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sand3d-voxel-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/voxel.wgsl").into()),
        });

        let camera_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("sand3d-camera-bgl"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(
                            std::mem::size_of::<CameraUniform>() as u64,
                        ),
                    },
                    count: None,
                }],
            });

        let face_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("sand3d-face-bgl"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(
                            std::mem::size_of::<GpuFace>() as u64
                        ),
                    },
                    count: None,
                }],
            });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sand3d-pipeline-layout"),
            bind_group_layouts: &[
                Some(&camera_bind_group_layout),
                Some(&face_bind_group_layout),
            ],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sand3d-voxel-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sand3d-camera-buffer"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sand3d-camera-bg"),
            layout: &camera_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        let face_capacity = 1usize;
        let face_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sand3d-face-buffer"),
            size: (face_capacity * std::mem::size_of::<GpuFace>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let face_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sand3d-face-bg"),
            layout: &face_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: face_buffer.as_entire_binding(),
            }],
        });

        let (_depth_texture, depth_view) = create_depth_texture(&device, &config);

        Ok(Self {
            surface,
            device,
            queue,
            config,
            clear_color: wgpu::Color {
                r: 0.035,
                g: 0.045,
                b: 0.06,
                a: 1.0,
            },
            needs_reconfigure: false,
            pipeline,
            camera_buffer,
            camera_bind_group,
            face_buffer,
            face_capacity,
            face_bind_group_layout,
            face_bind_group,
            depth_view,
            chunk_faces: Vec::new(),
            chunk_generation: Vec::new(),
            cached_config: None,
            total_face_count: 0,
        })
    }

    /// GPU device used by the renderer.
    #[inline]
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.config.width && height == self.config.height {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        let (_depth_texture, depth_view) = create_depth_texture(&self.device, &self.config);
        self.depth_view = depth_view;
    }

    pub fn set_clear_color(&mut self, color: wgpu::Color) {
        self.clear_color = color;
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Drops the cached chunk geometry so the next frame rebuilds everything.
    ///
    /// Call this after replacing the world with one that has the same
    /// configuration but different content.
    pub fn invalidate_world_cache(&mut self) {
        self.cached_config = None;
    }

    /// Renders the world as instanced visible faces and lets `overlay` draw on
    /// top of the colour target before the frame is presented.
    pub fn render_world_with_overlay<F>(
        &mut self,
        world: &World,
        camera: &Camera,
        overlay: F,
    ) -> Result<RenderStats, RendererError>
    where
        F: FnOnce(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::TextureView),
    {
        if self.needs_reconfigure {
            self.surface.configure(&self.device, &self.config);
            self.needs_reconfigure = false;
        }

        self.ensure_chunk_cache(world);
        let rebuilt_chunks = self.rebuild_dirty_chunks(world);
        if rebuilt_chunks > 0 {
            self.upload_faces();
        }

        let camera = camera.perspective(self.config.width, self.config.height);
        let camera_uniform = CameraUniform::from_camera(&camera);
        self.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera_uniform));

        let (frame, suboptimal) = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => (frame, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => (frame, true),
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(RenderStats {
                    face_count: self.total_face_count as u32,
                    rebuilt_chunks,
                });
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return Ok(RenderStats {
                    face_count: self.total_face_count as u32,
                    rebuilt_chunks,
                });
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(RendererError::Surface(
                    "the surface rejected the frame acquisition".to_owned(),
                ));
            }
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("sand3d-frame"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sand3d-voxel-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_bind_group(1, &self.face_bind_group, &[]);
            if self.total_face_count > 0 {
                pass.draw(0..6, 0..self.total_face_count as u32);
            }
        }

        overlay(&self.device, &self.queue, &mut encoder, &view);

        self.queue.submit(Some(encoder.finish()));
        self.queue.present(frame);

        if suboptimal {
            self.needs_reconfigure = true;
        }

        Ok(RenderStats {
            face_count: self.total_face_count as u32,
            rebuilt_chunks,
        })
    }

    /// Renders the world without an overlay pass.
    pub fn render_world(
        &mut self,
        world: &World,
        camera: &Camera,
    ) -> Result<RenderStats, RendererError> {
        self.render_world_with_overlay(world, camera, |_, _, _, _| {})
    }

    /// Backward-compatible clear-only render used before the world pass existed.
    pub fn render(&mut self) -> Result<(), RendererError> {
        if self.needs_reconfigure {
            self.surface.configure(&self.device, &self.config);
            self.needs_reconfigure = false;
        }

        let (frame, suboptimal) = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => (frame, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => (frame, true),
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(RendererError::Surface(
                    "the surface rejected the frame acquisition".to_owned(),
                ));
            }
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("sand3d-frame"),
            });
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sand3d-clear-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        self.queue.submit(Some(encoder.finish()));
        self.queue.present(frame);
        if suboptimal {
            self.needs_reconfigure = true;
        }
        Ok(())
    }

    fn ensure_chunk_cache(&mut self, world: &World) {
        let chunk_count = world.chunk_count();
        let config = world.config();
        if self.cached_config == Some(config) && self.chunk_faces.len() == chunk_count {
            return;
        }
        self.cached_config = Some(config);
        self.chunk_faces = vec![Vec::new(); chunk_count];
        self.chunk_generation = vec![u32::MAX; chunk_count];
        self.total_face_count = 0;
    }

    fn rebuild_dirty_chunks(&mut self, world: &World) -> u32 {
        let chunk_count = world.chunk_count();
        let mut needs_rebuild = vec![false; chunk_count];
        for chunk in 0..chunk_count {
            let generation = world
                .chunk_meta(chunk)
                .map(|meta| meta.generation())
                .unwrap_or(0);
            if self.chunk_generation[chunk] != generation {
                needs_rebuild[chunk] = true;
                let Some((cx, cy, cz)) = world.chunk_coords(chunk) else {
                    continue;
                };
                let config = world.config();
                let dims = [
                    (config.size[0] / config.chunk_size) as usize,
                    (config.size[1] / config.chunk_size) as usize,
                    (config.size[2] / config.chunk_size) as usize,
                ];
                let neighbors = [
                    (cx.wrapping_sub(1), cy, cz, cx > 0),
                    (cx + 1, cy, cz, cx + 1 < dims[0]),
                    (cx, cy.wrapping_sub(1), cz, cy > 0),
                    (cx, cy + 1, cz, cy + 1 < dims[1]),
                    (cx, cy, cz.wrapping_sub(1), cz > 0),
                    (cx, cy, cz + 1, cz + 1 < dims[2]),
                ];
                let sx = dims[0];
                let sy = dims[1];
                for (nx, ny, nz, valid) in neighbors {
                    if !valid {
                        continue;
                    }
                    let nidx = nx + ny * sx + nz * sx * sy;
                    if nidx < chunk_count {
                        needs_rebuild[nidx] = true;
                    }
                }
            }
        }

        let mut rebuilt = 0u32;
        for chunk in 0..chunk_count {
            if !needs_rebuild[chunk] {
                continue;
            }
            rebuild_chunk_faces(world, chunk, &mut self.chunk_faces[chunk]);
            let generation = world
                .chunk_meta(chunk)
                .map(|meta| meta.generation())
                .unwrap_or(0);
            self.chunk_generation[chunk] = generation;
            rebuilt += 1;
        }
        self.total_face_count = self.chunk_faces.iter().map(Vec::len).sum();
        rebuilt
    }

    fn upload_faces(&mut self) {
        let face_bytes = self.total_face_count.max(1) * std::mem::size_of::<GpuFace>();
        if face_bytes > self.face_capacity * std::mem::size_of::<GpuFace>() {
            let mut new_capacity = self.face_capacity.max(1);
            while new_capacity * std::mem::size_of::<GpuFace>() < face_bytes {
                new_capacity *= 2;
            }
            self.face_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sand3d-face-buffer"),
                size: (new_capacity * std::mem::size_of::<GpuFace>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.face_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sand3d-face-bg"),
                layout: &self.face_bind_group_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.face_buffer.as_entire_binding(),
                }],
            });
            self.face_capacity = new_capacity;
        }

        if self.total_face_count == 0 {
            let zero = GpuFace::zeroed();
            self.queue
                .write_buffer(&self.face_buffer, 0, bytemuck::bytes_of(&zero));
            return;
        }

        let mut offset = 0u64;
        for faces in &self.chunk_faces {
            if faces.is_empty() {
                continue;
            }
            let bytes = bytemuck::cast_slice(faces);
            self.queue.write_buffer(&self.face_buffer, offset, bytes);
            offset += bytes.len() as u64;
        }
    }
}

fn create_depth_texture(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sand3d-depth"),
        size: wgpu::Extent3d {
            width: config.width.max(1),
            height: config.height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn rebuild_chunk_faces(world: &World, chunk: usize, out: &mut Vec<GpuFace>) {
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

/// Creates the WGPU instance used by native and web applications.
pub fn create_instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    })
}

/// Requests a high-performance adapter compatible with `surface`.
pub async fn request_adapter(
    instance: &wgpu::Instance,
    surface: &wgpu::Surface<'_>,
) -> Result<wgpu::Adapter, RendererError> {
    instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })
        .await
        .map_err(|err| RendererError::NoSuitableAdapter(err.to_string()))
}

/// Requests the default device and queue for the adapter.
pub async fn request_device(
    adapter: &wgpu::Adapter,
) -> Result<(wgpu::Device, wgpu::Queue), RendererError> {
    adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("sand3d-device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::Performance,
            ..Default::default()
        })
        .await
        .map_err(|err| RendererError::Device(err.to_string()))
}
