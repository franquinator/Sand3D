/// Camera state for the voxel renderer.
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
    /// Creates a camera looking at a target.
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
