/// Stable material identifiers stored in the `material` SoA array.
///
/// The numeric values are part of the future save format: never reorder them
/// without a versioned migration.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Material {
    #[default]
    Empty = 0,
    Sand = 1,
    Wall = 2,
}

impl Material {
    pub const COUNT: usize = 3;

    #[inline(always)]
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Empty),
            1 => Some(Self::Sand),
            2 => Some(Self::Wall),
            _ => None,
        }
    }

    #[inline(always)]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        matches!(self, Self::Empty)
    }

    #[inline(always)]
    pub const fn is_solid(self) -> bool {
        !self.is_empty()
    }

    #[inline(always)]
    pub const fn is_falling(self) -> bool {
        matches!(self, Self::Sand)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_ids_are_stable() {
        assert_eq!(Material::Empty.as_u8(), 0);
        assert_eq!(Material::Sand.as_u8(), 1);
        assert_eq!(Material::Wall.as_u8(), 2);
        for value in 0..=2 {
            assert_eq!(Material::from_u8(value).unwrap().as_u8(), value);
        }
        assert_eq!(Material::from_u8(3), None);
    }

    #[test]
    fn material_classification() {
        assert!(Material::Empty.is_empty());
        assert!(!Material::Empty.is_solid());
        assert!(Material::Sand.is_solid());
        assert!(Material::Sand.is_falling());
        assert!(!Material::Wall.is_falling());
    }
}
