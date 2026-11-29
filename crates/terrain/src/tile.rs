//! What one tile holds.

use expanse_core::grid::TileOffset;

use crate::field::Fields;
use crate::prop::{Movement, VisionObstruction};

/// One tile of terrain: its fields, its biome, its effective movement and
/// vision obstruction, and the prop on it, if any.
///
/// Props are placed only through
/// [`Terrain::place_prop`](crate::Terrain::place_prop), which keeps footprints
/// whole and combines the prop's movement and vision obstruction with the
/// tile's biome, so a new tile has no prop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tile {
    pub fields: Fields,
    pub biome: BiomeIndex,
    /// Effective movement on this tile (biome combined with any prop), so that
    /// code reading the terrain never needs the biome table.
    movement: Movement,
    /// Effective vision obstruction on this tile (biome combined with any
    /// prop), so that code reading the terrain never needs the biome table.
    vision_obstruction: VisionObstruction,
    prop: PropCell,
}

impl Tile {
    /// A tile without a prop, with its biome's base movement and vision
    /// obstruction.
    #[must_use]
    pub const fn new(
        fields: Fields,
        biome: BiomeIndex,
        movement: Movement,
        vision_obstruction: VisionObstruction,
    ) -> Self {
        Self {
            fields,
            biome,
            movement,
            vision_obstruction,
            prop: PropCell::Empty,
        }
    }

    /// How this tile affects movement, combining its biome and any prop on it.
    #[must_use]
    pub const fn movement(&self) -> Movement {
        self.movement
    }

    /// How much this tile obstructs vision, combining its biome and any prop
    /// on it.
    #[must_use]
    pub const fn vision_obstruction(&self) -> VisionObstruction {
        self.vision_obstruction
    }

    /// The prop on this tile, or the part of one.
    #[must_use]
    pub const fn prop(&self) -> PropCell {
        self.prop
    }

    pub(crate) const fn set_biome(
        &mut self,
        biome: BiomeIndex,
        movement: Movement,
        vision_obstruction: VisionObstruction,
    ) {
        self.biome = biome;
        self.movement = movement;
        self.vision_obstruction = vision_obstruction;
    }

    pub(crate) fn set_prop(
        &mut self,
        prop: PropCell,
        movement: Movement,
        vision_obstruction: VisionObstruction,
    ) {
        self.prop = prop;
        self.movement = self.movement.combine(movement);
        self.vision_obstruction = self.vision_obstruction.combine(vision_obstruction);
    }
}

/// A biome, as its position in the biome table, which content supplies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BiomeIndex(pub u16);

/// A kind of prop, as its position in the prop list, which content supplies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PropIndex(pub u16);

/// What a tile holds of a prop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PropCell {
    /// No prop.
    Empty,
    /// The anchor tile of a prop, which says which prop it is.
    Anchor(PropIndex),
    /// Another tile of a prop's footprint, with the offset from this tile to
    /// the anchor.
    Part(PartOffset),
}

/// The offset from a footprint tile to its anchor, small enough to keep tiles
/// compact. [`Footprint`](crate::Footprint) guarantees that every offset fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PartOffset {
    dx: i8,
    dy: i8,
}

impl PartOffset {
    /// The offset back to the anchor from the tile at `from_anchor`, or `None`
    /// if it does not fit.
    pub(crate) fn back_from(from_anchor: TileOffset) -> Option<Self> {
        let dx = from_anchor.dx.checked_neg()?;
        let dy = from_anchor.dy.checked_neg()?;
        Some(Self {
            dx: i8::try_from(dx).ok()?,
            dy: i8::try_from(dy).ok()?,
        })
    }
}

impl From<PartOffset> for TileOffset {
    fn from(offset: PartOffset) -> Self {
        Self::new(i32::from(offset.dx), i32::from(offset.dy))
    }
}
