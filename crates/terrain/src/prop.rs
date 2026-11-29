//! Props and terrain traversal properties: movement, vision obstruction,
//! draw layers, footprints, and why placing a prop can fail.

use std::error::Error;
use std::fmt;

use expanse_core::grid::{TileOffset, TilePos};

use crate::tile::PartOffset;

/// How a biome or prop affects movement, as content defines it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MovementDefinition {
    /// Passable with a relative step-time penalty: `0.0` is clear (`1.0×`),
    /// `0.5` adds 50% (`1.5×`), up to [`Movement::MAX_PENALTY`].
    Passable(f64),
    /// Blocks movement completely.
    Impassable,
}

impl MovementDefinition {
    /// Passable with no movement penalty.
    pub const CLEAR: Self = Self::Passable(0.0);
}

impl Default for MovementDefinition {
    fn default() -> Self {
        Self::CLEAR
    }
}

/// How a tile, biome or prop affects movement, stored in one byte.
///
/// Either passable with a relative step-time penalty in whole percentage
/// points (`0` = clear, `50` = +50% step time, up to
/// [`MAX_PENALTY_PERCENT`](Self::MAX_PENALTY_PERCENT)), or impassable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Movement(u8);

impl Movement {
    /// Passable with no movement penalty.
    pub const CLEAR: Self = Self(0);

    /// Blocks movement completely.
    pub const IMPASSABLE: Self = Self(u8::MAX);

    /// The highest passable penalty, in percentage points.
    pub const MAX_PENALTY_PERCENT: u8 = u8::MAX - 1;

    /// The highest passable penalty, as a relative share (2.54 = +254%).
    pub const MAX_PENALTY: f64 = 2.54;

    /// A passable movement with a relative penalty of `percent` percent, or
    /// `None` if `percent` exceeds
    /// [`MAX_PENALTY_PERCENT`](Self::MAX_PENALTY_PERCENT).
    #[must_use]
    pub const fn from_penalty_percent(percent: u8) -> Option<Self> {
        if percent <= Self::MAX_PENALTY_PERCENT {
            Some(Self(percent))
        } else {
            None
        }
    }

    /// Converts a content [`MovementDefinition`], returning `None` if a
    /// passable penalty is negative, non-finite or above
    /// [`MAX_PENALTY`](Self::MAX_PENALTY).
    #[must_use]
    pub fn from_definition(definition: MovementDefinition) -> Option<Self> {
        match definition {
            MovementDefinition::Impassable => Some(Self::IMPASSABLE),
            MovementDefinition::Passable(penalty) => {
                if !(0.0..=Self::MAX_PENALTY).contains(&penalty) {
                    return None;
                }
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "penalty is checked to lie in 0.0..=2.54, so penalty * 100 rounds into 0..=254"
                )]
                let percent = (penalty * 100.0).round() as u8;
                Self::from_penalty_percent(percent)
            }
        }
    }

    /// Whether movement onto this tile is blocked.
    #[must_use]
    pub const fn is_impassable(self) -> bool {
        self.0 == u8::MAX
    }

    /// The relative step-time penalty in percentage points, or `None` if
    /// impassable.
    #[must_use]
    pub const fn penalty_percent(self) -> Option<u8> {
        if self.is_impassable() {
            None
        } else {
            Some(self.0)
        }
    }

    /// Combines two movement effects, such as a biome's and a prop's.
    ///
    /// Impassable dominates. Two passable penalties compound multiplicatively
    /// on step time (`(1 + a) * (1 + b) - 1`), saturated at
    /// [`MAX_PENALTY_PERCENT`](Self::MAX_PENALTY_PERCENT) so two passable
    /// layers never become impassable.
    #[must_use]
    pub fn combine(self, other: Self) -> Self {
        if self.is_impassable() || other.is_impassable() {
            return Self::IMPASSABLE;
        }
        let a = u32::from(self.0);
        let b = u32::from(other.0);
        let combined = a + b + (a * b + 50) / 100;
        let clamped = combined.min(u32::from(Self::MAX_PENALTY_PERCENT));
        Self(u8::try_from(clamped).unwrap_or(Self::MAX_PENALTY_PERCENT))
    }

    /// How many ticks a step with nominal duration `base_ticks` takes on this
    /// tile, rounded to the nearest tick, or `None` if impassable.
    #[must_use]
    pub fn step_ticks(self, base_ticks: u64) -> Option<u64> {
        if self.is_impassable() {
            return None;
        }
        let factor = 100_u128 + u128::from(self.0);
        let scaled = (u128::from(base_ticks) * factor + 50) / 100;
        Some(u64::try_from(scaled).unwrap_or(u64::MAX))
    }
}

/// How much a tile, biome or prop reduces vision passing through it, stored in
/// one byte as a percentage from `0` (transparent) to `100` (opaque).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct VisionObstruction(u8);

impl VisionObstruction {
    /// Transparent: no vision reduction.
    pub const NONE: Self = Self(0);

    /// Opaque: blocks vision completely.
    pub const OPAQUE: Self = Self(100);

    /// An obstruction of `percent` percent, or `None` if `percent > 100`.
    #[must_use]
    pub const fn from_percent(percent: u8) -> Option<Self> {
        if percent <= 100 {
            Some(Self(percent))
        } else {
            None
        }
    }

    /// Converts a content share in `0.0..=1.0`, returning `None` outside that
    /// range or for non-finite values.
    #[must_use]
    pub fn from_share(share: f64) -> Option<Self> {
        if !(0.0..=1.0).contains(&share) {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "share is checked to lie in 0.0..=1.0, so share * 100 rounds into 0..=100"
        )]
        let percent = (share * 100.0).round() as u8;
        Self::from_percent(percent)
    }

    /// The vision reduction, in percentage points (`0..=100`).
    #[must_use]
    pub const fn percent(self) -> u8 {
        self.0
    }

    /// Whether vision is blocked completely (`100%`).
    #[must_use]
    pub const fn is_opaque(self) -> bool {
        self.0 == 100
    }

    /// Combines two vision obstructions multiplicatively on transmittance:
    /// `1 - (1 - a) * (1 - b)`.
    #[must_use]
    pub fn combine(self, other: Self) -> Self {
        let transmittance_a = u32::from(100 - self.0);
        let transmittance_b = u32::from(100 - other.0);
        let transmittance = (transmittance_a * transmittance_b + 50) / 100;
        Self(u8::try_from(100 - transmittance).unwrap_or(100))
    }
}

/// Which vertical draw layer a prop's sprite belongs to.
///
/// Ground props are drawn before standing props and entities, so actors
/// approaching from any direction are always drawn on top of them. Standing
/// props share the anchor-row (`y`) sort with entities, so actors pass behind
/// or under their overhangs from the north and in front from the south.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum SpriteLayer {
    /// Flat on the ground, walked over: grass tufts, wildflowers, pebbles.
    Ground,
    /// Upright or overhanging, Y-sorted with entities: trees, rocks, shrubs.
    #[default]
    Standing,
}

/// The tiles a prop occupies, as offsets from its anchor tile.
///
/// The anchor is always part of the footprint. A footprint is content, and is
/// unrelated to the prop's sprite: a tree's image may cover several tiles
/// while it occupies only its trunk.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Footprint {
    /// The tiles other than the anchor, each distinct and non-zero: the
    /// offset from the anchor, and the way back that the tile stores.
    others: Vec<(TileOffset, PartOffset)>,
}

impl Footprint {
    /// A footprint of the anchor tile alone.
    #[must_use]
    pub const fn single_tile() -> Self {
        Self { others: Vec::new() }
    }

    /// A footprint of the anchor and the tiles at `others` from it.
    ///
    /// # Errors
    ///
    /// Returns an error if an offset repeats another or the anchor, or reaches
    /// too far from the anchor to be stored.
    pub fn new(others: impl IntoIterator<Item = TileOffset>) -> Result<Self, InvalidFootprint> {
        let mut checked: Vec<(TileOffset, PartOffset)> = Vec::new();
        for offset in others {
            let repeated = checked.iter().any(|&(earlier, _)| earlier == offset);
            if offset == TileOffset::new(0, 0) || repeated {
                return Err(InvalidFootprint::Repeated(offset));
            }
            let back = PartOffset::back_from(offset).ok_or(InvalidFootprint::TooFar(offset))?;
            checked.push((offset, back));
        }
        Ok(Self { others: checked })
    }

    /// The tiles of the footprint, as offsets from the anchor, the anchor
    /// first.
    pub fn offsets(&self) -> impl Iterator<Item = TileOffset> + '_ {
        std::iter::once(TileOffset::new(0, 0)).chain(self.others.iter().map(|&(offset, _)| offset))
    }

    /// The tiles other than the anchor: the offset from the anchor, and the
    /// way back.
    pub(crate) fn others(&self) -> &[(TileOffset, PartOffset)] {
        &self.others
    }
}

/// Why a [`Footprint`] was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidFootprint {
    /// The offset names the anchor or a tile already listed.
    Repeated(TileOffset),
    /// The offset reaches further from the anchor than a tile can record.
    TooFar(TileOffset),
}

impl fmt::Display for InvalidFootprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Repeated(offset) => write!(
                f,
                "the footprint lists the tile at ({}, {}) twice; the anchor is always included",
                offset.dx, offset.dy
            ),
            Self::TooFar(offset) => write!(
                f,
                "the footprint tile at ({}, {}) is too far from the anchor",
                offset.dx, offset.dy
            ),
        }
    }
}

impl Error for InvalidFootprint {}

/// Why a prop could not be placed. Nothing was changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementError {
    /// Part of the footprint lies beyond the north or south edge.
    BeyondEdge,
    /// The canonical tile is already taken, by another prop or by another
    /// tile of the same footprint wrapped around the world.
    Occupied(TilePos),
}

impl fmt::Display for PlacementError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BeyondEdge => write!(f, "the footprint reaches beyond the north or south edge"),
            Self::Occupied(tile) => write!(f, "the tile ({}, {}) is already taken", tile.x, tile.y),
        }
    }
}

impl Error for PlacementError {}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// Catches footprints that list a tile twice, which would make placement
    /// collide with itself, and offsets that tiles could not store, which
    /// would make placement panic.
    #[test]
    fn rejects_repeated_tiles_and_offsets_too_far_to_store() {
        let east = TileOffset::new(1, 0);
        assert_eq!(
            Footprint::new([east, east]),
            Err(InvalidFootprint::Repeated(east))
        );
        let anchor = TileOffset::new(0, 0);
        assert_eq!(
            Footprint::new([anchor]),
            Err(InvalidFootprint::Repeated(anchor))
        );
        let far = TileOffset::new(0, -128);
        assert_eq!(Footprint::new([far]), Err(InvalidFootprint::TooFar(far)));
        let furthest = [TileOffset::new(127, 0), TileOffset::new(-127, -127)];
        assert!(Footprint::new(furthest).is_ok());
    }

    /// Catches movement penalties that combine additively instead of
    /// multiplicatively, overflow into impassable, or fail to scale step ticks.
    #[test]
    fn movement_combines_multiplicatively_and_scales_step_ticks() {
        let slow_20 = Movement::from_penalty_percent(20).expect("valid");
        let slow_50 = Movement::from_penalty_percent(50).expect("valid");
        let slow_200 = Movement::from_penalty_percent(200).expect("valid");

        // 1.2 * 1.5 = 1.8 (+80%)
        assert_eq!(slow_20.combine(slow_50).penalty_percent(), Some(80));
        assert_eq!(Movement::CLEAR.combine(slow_50), slow_50);
        assert_eq!(slow_50.combine(Movement::IMPASSABLE), Movement::IMPASSABLE);
        assert_eq!(Movement::IMPASSABLE.combine(slow_50), Movement::IMPASSABLE);
        // Saturates at the highest passable penalty, never wrapping into impassable.
        assert_eq!(
            slow_200.combine(slow_200).penalty_percent(),
            Some(Movement::MAX_PENALTY_PERCENT)
        );
        assert!(!slow_200.combine(slow_200).is_impassable());

        assert_eq!(Movement::CLEAR.step_ticks(6), Some(6));
        assert_eq!(slow_50.step_ticks(6), Some(9));
        assert_eq!(slow_50.step_ticks(5), Some(8));
        assert_eq!(Movement::IMPASSABLE.step_ticks(6), None);
    }

    /// Catches vision obstructions that add linearly beyond 100% or lose
    /// opacity when combined with transparent tiles.
    #[test]
    fn vision_obstruction_combines_multiplicatively() {
        let half = VisionObstruction::from_percent(50).expect("valid");
        let light = VisionObstruction::from_percent(20).expect("valid");

        assert_eq!(VisionObstruction::NONE.combine(light), light);
        assert_eq!(half.combine(half).percent(), 75);
        assert_eq!(light.combine(half).percent(), 60);
        assert_eq!(
            light.combine(VisionObstruction::OPAQUE),
            VisionObstruction::OPAQUE
        );
        assert_eq!(
            VisionObstruction::OPAQUE.combine(VisionObstruction::NONE),
            VisionObstruction::OPAQUE
        );
    }

    /// Catches out-of-range or non-finite movement and vision definitions
    /// silently accepted as valid tile data.
    #[test]
    fn rejects_invalid_movement_and_vision_definitions() {
        for bad in [-0.1, 2.55, f64::NAN, f64::INFINITY] {
            assert_eq!(
                Movement::from_definition(MovementDefinition::Passable(bad)),
                None,
                "penalty {bad}"
            );
        }
        assert_eq!(
            Movement::from_definition(MovementDefinition::Passable(0.5)),
            Movement::from_penalty_percent(50)
        );
        assert_eq!(
            Movement::from_definition(MovementDefinition::Impassable),
            Some(Movement::IMPASSABLE)
        );

        for bad in [-0.01, 1.01, f64::NAN, f64::INFINITY] {
            assert_eq!(VisionObstruction::from_share(bad), None, "share {bad}");
        }
        assert_eq!(
            VisionObstruction::from_share(0.35),
            VisionObstruction::from_percent(35)
        );
    }
}
