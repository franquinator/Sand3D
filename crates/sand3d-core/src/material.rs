//! Material identifiers, movement kernels and the material registry.
//!
//! `Material` is an open identifier: the low values are reserved for the
//! built-in materials so saves stay stable, while `3..=255` belong to
//! user-defined materials. The byte itself is what the SoA buffer stores; the
//! [`MaterialRegistry`] holds the expensive metadata (name, color and kernel).
//!
//! # Movement kernel
//!
//! A kernel is a 3x3x3 neighbourhood. The centre is the voxel itself and is
//! ignored. Every other cell stores a priority:
//!
//! - `0` means "do not move there".
//! - `1..=255` is a priority; lower values are tried first.
//!
//! The registry precomputes a compact, priority-sorted list of active cells for
//! every material, in four tick rotations. The automaton therefore only visits
//! the cells a material actually uses, never all 26.

/// Stable material identifiers stored in the `material` SoA array.
///
/// The numeric values are part of the future save format: never change the
/// built-in values without a versioned migration.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Material(u8);

#[allow(non_upper_case_globals)]
impl Material {
    /// Empty space. Its identifier is always `0`.
    pub const Empty: Self = Self(0);
    /// Built-in sand. Its identifier is always `1`.
    pub const Sand: Self = Self(1);
    /// Built-in wall. Its identifier is always `2`.
    pub const Wall: Self = Self(2);

    /// First identifier available for user-defined materials.
    pub const FIRST_CUSTOM: u8 = 3;

    /// Wraps a raw byte. Every byte is a valid material identifier; identifiers
    /// that are not registered simply have no simulation behaviour.
    #[inline(always)]
    pub const fn from_u8(value: u8) -> Self {
        Self(value)
    }

    /// Raw identifier stored in the voxel buffer.
    #[inline(always)]
    pub const fn as_u8(self) -> u8 {
        self.0
    }

    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline(always)]
    pub const fn is_solid(self) -> bool {
        !self.is_empty()
    }

    /// `true` for the built-in identifiers that cannot be removed.
    #[inline(always)]
    pub const fn is_builtin(self) -> bool {
        self.0 < Self::FIRST_CUSTOM
    }
}

/// An 8-bit RGBA color stored with a material definition.
///
/// The core deliberately does not depend on `glam`; the renderer converts this
/// to its own vector type at mesh time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    /// Fully transparent black.
    pub const TRANSPARENT: Self = Self::new(0, 0, 0, 0);
    /// Fallback used for non-empty voxels whose material is not registered.
    pub const MISSING: Self = Self::new(255, 0, 255, 255);

    #[inline(always)]
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    #[inline(always)]
    pub const fn to_array(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }

    /// Converts to the normalized `0.0..=1.0` components used by the renderer.
    #[inline(always)]
    pub fn to_unit(self) -> [f32; 4] {
        [
            f32::from(self.r) / 255.0,
            f32::from(self.g) / 255.0,
            f32::from(self.b) / 255.0,
            f32::from(self.a) / 255.0,
        ]
    }
}

/// One non-zero cell of a movement kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelCell {
    pub dx: i8,
    pub dy: i8,
    pub dz: i8,
    pub priority: u8,
}

/// A 3x3x3 movement kernel with a priority per cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovementKernel {
    cells: [u8; Self::CELL_COUNT],
}

impl Default for MovementKernel {
    fn default() -> Self {
        Self::new()
    }
}

impl MovementKernel {
    /// Number of cells in the 3x3x3 neighbourhood, centre included.
    pub const CELL_COUNT: usize = 27;

    /// The centre offset is the voxel itself and is never simulated.
    pub const CENTER: usize = 13;

    /// Tries to place a priority on every cell.
    #[inline(always)]
    pub const fn set_priority(&mut self, dx: i8, dy: i8, dz: i8, priority: u8) -> bool {
        match Self::index_of(dx, dy, dz) {
            Some(index) if index != Self::CENTER => {
                self.cells[index] = priority;
                true
            }
            _ => false,
        }
    }

    /// Reads the priority of a cell. Out-of-range cells and the centre return
    /// `0`.
    #[inline(always)]
    pub const fn priority(&self, dx: i8, dy: i8, dz: i8) -> u8 {
        match Self::index_of(dx, dy, dz) {
            Some(index) if index != Self::CENTER => self.cells[index],
            _ => 0,
        }
    }

    /// `true` if at least one non-centre cell is enabled.
    #[inline]
    pub fn has_movement(&self) -> bool {
        self.iter_active().next().is_some()
    }

    /// Iterates the enabled cells in canonical (not priority) order.
    pub fn iter_active(&self) -> impl Iterator<Item = KernelCell> + '_ {
        (0..Self::CELL_COUNT)
            .filter(|&index| index != Self::CENTER && self.cells[index] != 0)
            .map(|index| {
                let (dx, dy, dz) = Self::coords_of(index);
                KernelCell {
                    dx,
                    dy,
                    dz,
                    priority: self.cells[index],
                }
            })
    }

    /// Raw priorities, useful for tooling and future serialization.
    #[inline(always)]
    pub const fn cells(&self) -> &[u8; Self::CELL_COUNT] {
        &self.cells
    }

    /// Powder: falls down, then tries the four horizontal diagonals below.
    pub fn powder() -> Self {
        let mut kernel = Self::new();
        kernel.set_priority(0, -1, 0, 1);
        for (dx, dz) in Self::CARDINALS {
            kernel.set_priority(dx, -1, dz, 2);
        }
        kernel
    }

    /// Liquid: falls, then slides diagonally and horizontally.
    pub fn liquid() -> Self {
        let mut kernel = Self::powder();
        for (dx, dz) in Self::CARDINALS {
            kernel.set_priority(dx, 0, dz, 3);
        }
        kernel
    }

    /// Gas: rises, then slides diagonally and horizontally.
    pub fn gas() -> Self {
        let mut kernel = Self::new();
        kernel.set_priority(0, 1, 0, 1);
        for (dx, dz) in Self::CARDINALS {
            kernel.set_priority(dx, 1, dz, 2);
        }
        for (dx, dz) in Self::CARDINALS {
            kernel.set_priority(dx, 0, dz, 3);
        }
        kernel
    }

    /// A material that never moves and cannot be displaced.
    pub const fn static_material() -> Self {
        Self::new()
    }

    /// Empty kernel: all cells disabled.
    #[inline(always)]
    pub const fn new() -> Self {
        Self {
            cells: [0; Self::CELL_COUNT],
        }
    }

    /// Canonical horizontal ring order. It matches the historical sand
    /// diagonal order, so rotating the powder preset preserves that behaviour.
    const CARDINALS: [(i8, i8); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

    /// Converts a signed offset to a kernel index.
    #[inline(always)]
    pub const fn index_of(dx: i8, dy: i8, dz: i8) -> Option<usize> {
        if dx < -1 || dx > 1 || dy < -1 || dy > 1 || dz < -1 || dz > 1 {
            return None;
        }
        Some((dx + 1) as usize + 3 * (dy + 1) as usize + 9 * (dz + 1) as usize)
    }

    /// Converts a kernel index back to a signed offset.
    #[inline(always)]
    pub const fn coords_of(index: usize) -> (i8, i8, i8) {
        let dx = (index % 3) as i8 - 1;
        let dy = ((index / 3) % 3) as i8 - 1;
        let dz = (index / 9) as i8 - 1;
        (dx, dy, dz)
    }

    /// Stable tie-break order: cardinals first in the historical sand order,
    /// then corners, then the vertical axis.
    #[inline]
    fn direction_rank(dx: i8, dz: i8, dy: i8) -> u16 {
        let horizontal = Self::CARDINALS
            .iter()
            .position(|&(x, z)| x == dx && z == dz)
            .or_else(|| {
                const CORNERS: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
                CORNERS
                    .iter()
                    .position(|&(x, z)| x == dx && z == dz)
                    .map(|index| index + 4)
            })
            .unwrap_or(8);
        horizontal as u16 * 3 + (dy + 1) as u16
    }
}

/// Simulation-side descriptor for one material.
///
/// Kept fixed-size and `Copy` so the automaton can index a 256-entry table and
/// read it from worker threads without locking or allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MaterialSim {
    pub(crate) density: u8,
    pub(crate) flags: u8,
    pub(crate) rotations: [RotationCells; 4],
}

impl MaterialSim {
    pub(crate) const INERT: Self = Self {
        density: 0,
        flags: 0,
        rotations: [RotationCells::EMPTY; 4],
    };

    /// `true` if the material has at least one active kernel cell.
    #[inline(always)]
    pub(crate) fn is_movable(self) -> bool {
        self.flags & SIM_CAN_MOVE != 0
    }

    /// `true` if a denser material may swap places with this one.
    #[inline(always)]
    pub(crate) fn is_displaceable(self) -> bool {
        self.flags & SIM_DISPLACEABLE != 0
    }

    fn from_definition(definition: &MaterialDefinition) -> Self {
        let mut entries: Vec<(u8, u16, SimCell)> = definition
            .kernel
            .iter_active()
            .map(|cell| {
                (
                    cell.priority,
                    MovementKernel::direction_rank(cell.dx, cell.dz, cell.dy),
                    SimCell::new(cell.dx, cell.dy, cell.dz),
                )
            })
            .collect();
        entries.sort_unstable_by_key(|&(priority, rank, _)| (priority, rank));

        let mut rotations = [RotationCells::EMPTY; 4];
        for (rotation, table) in rotations.iter_mut().enumerate() {
            let mut cursor = 0;
            while cursor < entries.len() {
                let start = cursor;
                let priority = entries[cursor].0;
                while cursor < entries.len() && entries[cursor].0 == priority {
                    cursor += 1;
                }
                let group = &entries[start..cursor];
                let offset = rotation % group.len();
                for step in 0..group.len() {
                    let entry = group[(step + offset) % group.len()];
                    table.cells[table.count as usize] = entry.2;
                    table.count += 1;
                }
            }
        }

        let movable = definition.kernel.has_movement();
        Self {
            density: definition.density,
            flags: if movable {
                SIM_CAN_MOVE | SIM_DISPLACEABLE
            } else {
                0
            },
            rotations,
        }
    }
}

pub(crate) const SIM_CAN_MOVE: u8 = 1 << 0;
pub(crate) const SIM_DISPLACEABLE: u8 = 1 << 1;

/// One precomputed movement cell, stored as a compact kernel index.
///
/// Keeping a single byte per cell shrinks a full simulation table entry to
/// roughly two cache lines, which matters because the automaton reads it for
/// every voxel of every active chunk. The signed offsets are recovered on
/// demand with [`MovementKernel::coords_of`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SimCell {
    pub(crate) kernel_index: u8,
}

impl SimCell {
    pub(crate) const ZERO: Self = Self { kernel_index: 13 };

    #[inline(always)]
    const fn new(dx: i8, dy: i8, dz: i8) -> Self {
        Self {
            kernel_index: ((dx + 1) as u8) + 3 * ((dy + 1) as u8) + 9 * ((dz + 1) as u8),
        }
    }

    /// Signed offsets of this cell. The index is always in `0..27`.
    #[inline(always)]
    pub(crate) const fn coords(self) -> (i8, i8, i8) {
        MovementKernel::coords_of(self.kernel_index as usize)
    }
}

/// Active cells for one of the four deterministic tick rotations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RotationCells {
    pub(crate) cells: [SimCell; 26],
    pub(crate) count: u8,
}

impl RotationCells {
    pub(crate) const EMPTY: Self = Self {
        cells: [SimCell::ZERO; 26],
        count: 0,
    };
}

/// Editable material definition stored in the registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialDefinition {
    pub name: String,
    pub color: Rgba8,
    pub density: u8,
    pub kernel: MovementKernel,
}

impl MaterialDefinition {
    /// Creates a definition. Density `0` is reserved for `Empty`.
    pub fn new(name: impl Into<String>, color: Rgba8, density: u8, kernel: MovementKernel) -> Self {
        Self {
            name: name.into(),
            color,
            density,
            kernel,
        }
    }

    /// Definition of the built-in empty material.
    pub fn empty() -> Self {
        Self::new(
            "Empty",
            Rgba8::TRANSPARENT,
            0,
            MovementKernel::static_material(),
        )
    }

    /// Definition of the built-in sand material.
    pub fn sand() -> Self {
        Self::new(
            "Sand",
            Rgba8::new(230, 199, 115, 255),
            100,
            MovementKernel::powder(),
        )
    }

    /// Definition of the built-in wall material.
    pub fn wall() -> Self {
        Self::new(
            "Wall",
            Rgba8::new(115, 117, 128, 255),
            255,
            MovementKernel::static_material(),
        )
    }

    fn validate(&self) -> Result<(), MaterialError> {
        if self.density == 0 {
            return Err(MaterialError::InvalidDensity);
        }
        Ok(())
    }
}

/// Errors produced by the material registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialError {
    /// All `3..=255` identifiers are already in use.
    NoFreeMaterialId,
    /// The identifier has no registered definition.
    UnknownMaterial(Material),
    /// Built-in materials cannot be removed.
    BuiltinMaterial(Material),
    /// The empty material cannot be redefined.
    ImmutableMaterial(Material),
    /// Custom materials must have a density in `1..=255`.
    InvalidDensity,
}

impl core::fmt::Display for MaterialError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NoFreeMaterialId => f.write_str("no free material identifier"),
            Self::UnknownMaterial(material) => {
                write!(f, "unknown material identifier {}", material.as_u8())
            }
            Self::BuiltinMaterial(material) => {
                write!(f, "material {} is built in", material.as_u8())
            }
            Self::ImmutableMaterial(material) => {
                write!(f, "material {} cannot be redefined", material.as_u8())
            }
            Self::InvalidDensity => f.write_str("density must be in 1..=255"),
        }
    }
}

impl std::error::Error for MaterialError {}

/// Owns every material definition and the compact table used by the automaton.
///
/// The registry is immutable during a tick: workers read the fixed simulation
/// table through `&World`, so the hot loop needs no locks.
#[derive(Clone, Debug)]
pub struct MaterialRegistry {
    definitions: Vec<Option<MaterialDefinition>>,
    sim: Box<[MaterialSim; 256]>,
}

impl Default for MaterialRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl MaterialRegistry {
    /// Creates a registry with the three built-in materials.
    pub fn new() -> Self {
        let mut registry = Self {
            definitions: vec![None; 256],
            sim: Box::new(std::array::from_fn(|_| MaterialSim::INERT)),
        };
        registry.install(Material::Empty, MaterialDefinition::empty());
        registry.install(Material::Sand, MaterialDefinition::sand());
        registry.install(Material::Wall, MaterialDefinition::wall());
        registry
    }

    /// Registers a new user-defined material and returns its identifier.
    pub fn create(&mut self, definition: MaterialDefinition) -> Result<Material, MaterialError> {
        definition.validate()?;
        let id = (Material::FIRST_CUSTOM..=u8::MAX)
            .find(|&value| self.definitions[value as usize].is_none())
            .ok_or(MaterialError::NoFreeMaterialId)?;
        let material = Material::from_u8(id);
        self.set_definition(material, definition);
        Ok(material)
    }

    /// Replaces an existing definition. Built-in `Sand` and `Wall` may be
    /// edited; `Empty` cannot.
    pub fn update(
        &mut self,
        material: Material,
        definition: MaterialDefinition,
    ) -> Result<(), MaterialError> {
        if material == Material::Empty {
            return Err(MaterialError::ImmutableMaterial(material));
        }
        if self.definitions[material.as_u8() as usize].is_none() {
            return Err(MaterialError::UnknownMaterial(material));
        }
        definition.validate()?;
        self.set_definition(material, definition);
        Ok(())
    }

    /// Removes a user-defined material. Built-in identifiers are protected.
    ///
    /// Voxels that still reference the identifier are the caller's
    /// responsibility; [`crate::World::remove_material`] clears them.
    pub fn remove(&mut self, material: Material) -> Result<(), MaterialError> {
        if material.is_builtin() {
            return Err(MaterialError::BuiltinMaterial(material));
        }
        let index = material.as_u8() as usize;
        if self.definitions[index].is_none() {
            return Err(MaterialError::UnknownMaterial(material));
        }
        self.definitions[index] = None;
        self.sim[index] = MaterialSim::INERT;
        Ok(())
    }

    /// Definition of a registered material.
    #[inline]
    pub fn get(&self, material: Material) -> Option<&MaterialDefinition> {
        self.definitions[material.as_u8() as usize].as_ref()
    }

    /// `true` if the identifier is registered.
    #[inline]
    pub fn contains(&self, material: Material) -> bool {
        self.definitions[material.as_u8() as usize].is_some()
    }

    /// Color of a material. Unregistered identifiers use a debug magenta.
    #[inline]
    pub fn color(&self, material: Material) -> Rgba8 {
        self.get(material)
            .map(|definition| definition.color)
            .unwrap_or(Rgba8::MISSING)
    }

    /// Density of a material; unregistered identifiers behave as vacuum.
    #[inline]
    pub fn density(&self, material: Material) -> u8 {
        self.get(material)
            .map(|definition| definition.density)
            .unwrap_or(0)
    }

    /// Iterates registered materials in identifier order.
    pub fn iter(&self) -> impl Iterator<Item = (Material, &MaterialDefinition)> + '_ {
        self.definitions
            .iter()
            .enumerate()
            .filter_map(|(index, definition)| {
                definition
                    .as_ref()
                    .map(|definition| (Material::from_u8(index as u8), definition))
            })
    }

    /// Number of registered materials, built-ins included.
    #[inline]
    pub fn len(&self) -> usize {
        self.definitions
            .iter()
            .filter(|definition| definition.is_some())
            .count()
    }

    /// `true` if no material is registered (never true for a valid registry).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Fixed simulation table indexed by raw material byte.
    #[inline(always)]
    pub(crate) fn sim_table(&self) -> &[MaterialSim; 256] {
        &self.sim
    }

    /// Simulation descriptor for one material.
    #[inline(always)]
    pub(crate) fn sim(&self, material: Material) -> MaterialSim {
        self.sim[material.as_u8() as usize]
    }

    fn install(&mut self, material: Material, definition: MaterialDefinition) {
        self.set_definition(material, definition);
    }

    fn set_definition(&mut self, material: Material, definition: MaterialDefinition) {
        let index = material.as_u8() as usize;
        let sim = MaterialSim::from_definition(&definition);
        self.definitions[index] = Some(definition);
        self.sim[index] = sim;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_ids_are_stable_and_open() {
        assert_eq!(Material::Empty.as_u8(), 0);
        assert_eq!(Material::Sand.as_u8(), 1);
        assert_eq!(Material::Wall.as_u8(), 2);
        for value in [0, 1, 2, 3, 128, 255] {
            assert_eq!(Material::from_u8(value).as_u8(), value);
        }
        assert!(Material::Empty.is_empty());
        assert!(!Material::Sand.is_empty());
        assert!(Material::Wall.is_builtin());
        assert!(!Material::from_u8(3).is_builtin());
    }

    #[test]
    fn kernel_ignores_the_centre_and_out_of_range_cells() {
        let mut kernel = MovementKernel::new();
        assert!(!kernel.set_priority(0, 0, 0, 9));
        assert!(!kernel.set_priority(2, 0, 0, 1));
        assert_eq!(kernel.priority(0, 0, 0), 0);
        assert!(!kernel.has_movement());

        assert!(kernel.set_priority(0, -1, 0, 1));
        assert_eq!(kernel.priority(0, -1, 0), 1);
        assert!(kernel.has_movement());
    }

    #[test]
    fn powder_kernel_matches_the_historical_sand_order() {
        let kernel = MovementKernel::powder();
        assert_eq!(kernel.priority(0, -1, 0), 1);
        for (dx, dz) in MovementKernel::CARDINALS {
            assert_eq!(kernel.priority(dx, -1, dz), 2);
        }
        assert_eq!(kernel.iter_active().count(), 5);
    }

    #[test]
    fn liquid_and_gas_presets_include_lateral_cells() {
        assert_eq!(MovementKernel::liquid().iter_active().count(), 9);
        assert_eq!(MovementKernel::gas().iter_active().count(), 9);
        assert!(
            MovementKernel::static_material()
                .iter_active()
                .next()
                .is_none()
        );
    }

    #[test]
    fn simulation_cells_are_priority_sorted_and_rotated() {
        let sim = MaterialSim::from_definition(&MaterialDefinition::sand());
        for table in &sim.rotations {
            assert_eq!(table.count, 5);
            // Below is always first because it has the lowest priority.
            assert_eq!(
                (table.cells[0].coords().0, table.cells[0].coords().1),
                (0, -1)
            );
        }
        // Rotations 0 and 1 must differ inside the diagonal group.
        assert_ne!(sim.rotations[0].cells[1], sim.rotations[1].cells[1]);
    }

    #[test]
    fn simulation_table_entry_stays_cache_friendly() {
        // The automaton reads this entry for every voxel of every active chunk.
        // Keep it within two cache lines so the generic kernel stays close to
        // the old sand-only hot loop.
        assert!(core::mem::size_of::<MaterialSim>() <= 128);
    }

    #[test]
    fn registry_assigns_and_reuses_custom_ids() {
        let mut registry = MaterialRegistry::new();
        let definition = MaterialDefinition::new(
            "Water",
            Rgba8::new(40, 80, 220, 255),
            60,
            MovementKernel::liquid(),
        );
        let first = registry.create(definition.clone()).unwrap();
        let second = registry.create(definition).unwrap();
        assert_eq!(first, Material::from_u8(3));
        assert_eq!(second, Material::from_u8(4));
        assert!(registry.contains(first));
        assert_eq!(registry.len(), 5);

        registry.remove(first).unwrap();
        assert!(!registry.contains(first));
        let reused = registry
            .create(MaterialDefinition::new(
                "Oil",
                Rgba8::new(120, 80, 30, 255),
                40,
                MovementKernel::liquid(),
            ))
            .unwrap();
        assert_eq!(reused, first);
    }

    #[test]
    fn registry_rejects_invalid_operations() {
        let mut registry = MaterialRegistry::new();
        assert_eq!(
            registry.create(MaterialDefinition::new(
                "Vacuum",
                Rgba8::TRANSPARENT,
                0,
                MovementKernel::powder()
            )),
            Err(MaterialError::InvalidDensity)
        );
        assert_eq!(
            registry.remove(Material::Sand),
            Err(MaterialError::BuiltinMaterial(Material::Sand))
        );
        assert_eq!(
            registry.update(
                Material::Empty,
                MaterialDefinition::new("X", Rgba8::TRANSPARENT, 1, MovementKernel::powder())
            ),
            Err(MaterialError::ImmutableMaterial(Material::Empty))
        );
        assert_eq!(
            registry.remove(Material::from_u8(200)),
            Err(MaterialError::UnknownMaterial(Material::from_u8(200)))
        );
    }

    #[test]
    fn registry_colors_and_density_are_available_to_callers() {
        let registry = MaterialRegistry::new();
        assert_eq!(
            registry.color(Material::Sand),
            Rgba8::new(230, 199, 115, 255)
        );
        assert_eq!(registry.density(Material::Sand), 100);
        assert_eq!(registry.color(Material::from_u8(200)), Rgba8::MISSING);
        assert_eq!(registry.density(Material::from_u8(200)), 0);
    }
}
