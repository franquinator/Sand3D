//! World-level material registry operations.
//!
//! The registry itself lives in [`crate::material::MaterialRegistry`]; this
//! module connects it to the world. Creating a definition is configuration and
//! does not touch voxels. Updating can require a remesh (color) or a new
//! activation sweep (movement rule). Removing a material also clears every
//! voxel that referenced it, keeping both buffers in sync.

use crate::material::{Material, MaterialDefinition, MaterialError, MaterialRegistry, Rgba8};

use super::World;

impl World {
    /// Read-only access to the material registry.
    #[inline]
    pub fn materials(&self) -> &MaterialRegistry {
        &self.materials
    }

    /// Registered definition of a material, if any.
    #[inline]
    pub fn material_definition(&self, material: Material) -> Option<&MaterialDefinition> {
        self.materials.get(material)
    }

    /// Color used by the renderer for a material.
    #[inline]
    pub fn material_color(&self, material: Material) -> Rgba8 {
        self.materials.color(material)
    }

    /// Density used by the movement rule for a material.
    #[inline]
    pub fn material_density(&self, material: Material) -> u8 {
        self.materials.density(material)
    }

    /// Registers a new user-defined material.
    ///
    /// No voxel uses it yet, so no buffer or chunk metadata changes.
    pub fn create_material(
        &mut self,
        definition: MaterialDefinition,
    ) -> Result<Material, MaterialError> {
        self.materials.create(definition)
    }

    /// Replaces an existing material definition.
    ///
    /// A color change bumps every chunk generation so the renderer remeshes
    /// with the new color. A kernel or density change wakes every chunk so the
    /// automaton re-evaluates it; no buffer copy is forced because voxels did
    /// not change.
    pub fn update_material(
        &mut self,
        material: Material,
        definition: MaterialDefinition,
    ) -> Result<(), MaterialError> {
        let previous = self.materials.get(material).cloned();
        self.materials.update(material, definition)?;
        let current = self
            .materials
            .get(material)
            .expect("update_material validated the identifier");
        let current_color = current.color;
        let current_movement = (current.kernel, current.density);

        if previous.as_ref().map(|def| def.color) != Some(current_color) {
            self.bump_all_chunk_generations();
        }
        if previous.as_ref().map(|def| (def.kernel, def.density)) != Some(current_movement) {
            self.mark_all_chunks_active();
        }
        Ok(())
    }

    /// Removes a user-defined material and turns its voxels into `Empty`.
    ///
    /// Both buffers are updated, so no resynchronisation is needed. Affected
    /// chunks bump their generation for the renderer and wake their neighbours
    /// because removing a material can free voxels above it.
    pub fn remove_material(&mut self, material: Material) -> Result<(), MaterialError> {
        self.materials.remove(material)?;
        self.clear_material_voxels(material);
        Ok(())
    }

    fn clear_material_voxels(&mut self, material: Material) {
        if material.is_empty() {
            return;
        }

        let value = material.as_u8();
        let mut touched = vec![false; self.chunk_count()];
        for index in 0..self.volume() {
            if self.front.material(index).as_u8() != value {
                continue;
            }
            self.front.set_material(index, Material::Empty);
            self.back.set_material(index, Material::Empty);
            touched[self.layout.chunk_index_of_linear(index)] = true;
        }

        for (chunk, was_touched) in touched.into_iter().enumerate() {
            if !was_touched {
                continue;
            }
            self.chunk_meta[chunk].bump_generation();
            self.chunk_meta[chunk].mark_active();
            self.wake_neighbors_active(chunk);
        }
    }

    fn bump_all_chunk_generations(&mut self) {
        for meta in &self.chunk_meta {
            meta.bump_generation();
        }
    }

    fn mark_all_chunks_active(&mut self) {
        for meta in &self.chunk_meta {
            meta.mark_active();
        }
    }
}
