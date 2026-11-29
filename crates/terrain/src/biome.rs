//! The biome table and the prop kinds: content that gives the terrain its
//! meaning.
//!
//! The engine never names a biome or a prop kind. Content supplies them as
//! definitions, in units a person can read, and [`BiomeTable::new`] checks and
//! converts them.

use std::error::Error;
use std::fmt;
use std::ops::Range;

use expanse_core::asset::{GroundId, SpriteId};
use expanse_core::grid::TileOffset;

use crate::field::{Field, Fields};
use crate::prop::{
    Footprint, InvalidFootprint, Movement, MovementDefinition, SpriteLayer, VisionObstruction,
};
use crate::tile::{BiomeIndex, PropIndex};

/// A biome, as content defines it.
#[derive(Debug, Clone, PartialEq)]
pub struct BiomeDefinition {
    /// The stable name, by which saves will refer to the biome.
    pub name: String,
    /// The range of each field that the biome accepts.
    pub ranges: FieldRanges,
    /// The biome's colour on maps, in sRGB.
    pub map_colour: [u8; 3],
    /// What the biome's ground looks like.
    pub ground: GroundId,
    /// How the biome's ground affects movement (impassable, clear or penalty).
    pub movement: MovementDefinition,
    /// How much the biome's terrain obstructs vision, from `0.0` (none) to
    /// `1.0` (opaque).
    pub vision_obstruction: f64,
    /// The props placed in the biome.
    pub props: Vec<BiomePropDefinition>,
}

/// The range of each field that a biome accepts, in the field's unit (see
/// [`Field::unit_range`]). A range includes its start and excludes its end,
/// except that a range ending at the top of the unit includes it. A field
/// without a range accepts any value.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FieldRanges {
    pub elevation: Option<Range<f64>>,
    pub winter_temperature: Option<Range<f64>>,
    pub summer_temperature: Option<Range<f64>>,
    pub moisture: Option<Range<f64>>,
    pub vegetation: Option<Range<f64>>,
}

impl FieldRanges {
    fn get(&self, field: Field) -> Option<&Range<f64>> {
        match field {
            Field::Elevation => self.elevation.as_ref(),
            Field::WinterTemperature => self.winter_temperature.as_ref(),
            Field::SummerTemperature => self.summer_temperature.as_ref(),
            Field::Moisture => self.moisture.as_ref(),
            Field::Vegetation => self.vegetation.as_ref(),
        }
    }
}

/// A prop kind placed in a biome, as content defines it.
#[derive(Debug, Clone, PartialEq)]
pub struct BiomePropDefinition {
    /// The name of the prop kind.
    pub kind: String,
    /// The chance that a tile of the biome anchors a prop of this kind, on
    /// average over the biome.
    pub density: f64,
    /// How the density varies from place to place, if it does.
    pub variation: Option<Variation>,
}

/// Smooth variation of a prop kind's density, which groups props: groves in
/// open land, clearings in woods, clusters of rocks or patches of wildflowers.
///
/// Where the variation's noise is `n`, between −1 and 1, the chance is the
/// density times `1 + strength × n`. The average stays the density.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Variation {
    /// The size of the variation's features, in tiles.
    pub scale_tiles: f64,
    /// How far the density moves away from its average, as a share of it.
    pub strength: f64,
}

/// A kind of prop, as content defines it.
#[derive(Debug, Clone, PartialEq)]
pub struct PropKindDefinition {
    /// The stable name.
    pub name: String,
    /// The tiles the prop occupies besides its anchor, as offsets from the
    /// anchor. Empty for a prop of one tile.
    pub footprint: Vec<TileOffset>,
    /// How the prop affects movement (impassable, clear or penalty).
    pub movement: MovementDefinition,
    /// How much the prop obstructs vision, from `0.0` (none) to `1.0`
    /// (opaque).
    pub vision_obstruction: f64,
    /// What the prop looks like.
    pub sprite: SpriteId,
    /// Which vertical draw layer the prop's sprite belongs to.
    pub layer: SpriteLayer,
}

/// The biomes, in order, and the prop kinds they place.
///
/// A tile takes the first biome whose ranges all contain its fields. The
/// last biome has no ranges, so every tile gets one.
#[derive(Debug, Clone, PartialEq)]
pub struct BiomeTable {
    biomes: Vec<Biome>,
    prop_kinds: Vec<PropKind>,
}

/// A biome of a [`BiomeTable`].
#[derive(Debug, Clone, PartialEq)]
pub struct Biome {
    name: String,
    /// For each field in [`Field::ALL`] order, the quantised values accepted:
    /// from the start included to the end excluded.
    ranges: [Option<Range<u32>>; Field::ALL.len()],
    map_colour: [u8; 3],
    ground: GroundId,
    movement: Movement,
    vision_obstruction: VisionObstruction,
    props: Vec<BiomeProp>,
}

impl Biome {
    /// The stable name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The colour on maps, in sRGB.
    #[must_use]
    pub const fn map_colour(&self) -> [u8; 3] {
        self.map_colour
    }

    /// What the biome's ground looks like.
    #[must_use]
    pub const fn ground(&self) -> &GroundId {
        &self.ground
    }

    /// How the biome's ground affects movement.
    #[must_use]
    pub const fn movement(&self) -> Movement {
        self.movement
    }

    /// How much the biome's terrain obstructs vision.
    #[must_use]
    pub const fn vision_obstruction(&self) -> VisionObstruction {
        self.vision_obstruction
    }

    /// The prop kinds placed in the biome, in the order content lists them.
    #[must_use]
    pub fn props(&self) -> &[BiomeProp] {
        &self.props
    }

    /// Whether every range of the biome contains the field's value.
    fn accepts(&self, fields: &Fields) -> bool {
        Field::ALL.iter().zip(&self.ranges).all(|(&field, range)| {
            range
                .as_ref()
                .is_none_or(|range| range.contains(&u32::from(fields.get(field))))
        })
    }
}

/// A prop kind placed in a biome, checked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiomeProp {
    /// The prop kind.
    pub kind: PropIndex,
    /// The average chance that a tile anchors a prop of this kind, between 0
    /// and 1.
    pub density: f64,
    /// How the density varies, if it does. It never takes the chance below 0
    /// or above 1.
    pub variation: Option<Variation>,
}

/// A prop kind of a [`BiomeTable`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropKind {
    name: String,
    footprint: Footprint,
    movement: Movement,
    vision_obstruction: VisionObstruction,
    sprite: SpriteId,
    layer: SpriteLayer,
}

impl PropKind {
    /// The stable name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The tiles the prop occupies.
    #[must_use]
    pub const fn footprint(&self) -> &Footprint {
        &self.footprint
    }

    /// How the prop affects movement.
    #[must_use]
    pub const fn movement(&self) -> Movement {
        self.movement
    }

    /// How much the prop obstructs vision.
    #[must_use]
    pub const fn vision_obstruction(&self) -> VisionObstruction {
        self.vision_obstruction
    }

    /// What the prop looks like.
    #[must_use]
    pub const fn sprite(&self) -> &SpriteId {
        &self.sprite
    }

    /// Which vertical draw layer the prop's sprite belongs to.
    #[must_use]
    pub const fn layer(&self) -> SpriteLayer {
        self.layer
    }
}

impl BiomeTable {
    /// Checks the definitions and converts them to the terrain's units.
    ///
    /// # Errors
    ///
    /// Returns an error naming the problem if the table is empty, if its last
    /// biome has ranges, if a name repeats, if a range, density, movement
    /// penalty or vision obstruction lies outside its unit or a variation
    /// could take the chance below 0 or above 1, if a biome names an unknown
    /// prop kind, or if a footprint is invalid.
    pub fn new(
        biomes: Vec<BiomeDefinition>,
        prop_kinds: Vec<PropKindDefinition>,
    ) -> Result<Self, InvalidBiomeTable> {
        let prop_kinds = check_prop_kinds(prop_kinds)?;
        let last = biomes.last().ok_or(InvalidBiomeTable::NoBiomes)?;
        if Field::ALL
            .iter()
            .any(|&field| last.ranges.get(field).is_some())
        {
            return Err(InvalidBiomeTable::LastBiomeHasRanges(last.name.clone()));
        }
        if u16::try_from(biomes.len()).is_err() {
            return Err(InvalidBiomeTable::TooManyBiomes);
        }
        let mut checked: Vec<Biome> = Vec::with_capacity(biomes.len());
        for biome in biomes {
            if checked.iter().any(|earlier| earlier.name == biome.name) {
                return Err(InvalidBiomeTable::RepeatedName(biome.name));
            }
            checked.push(check_biome(biome, &prop_kinds)?);
        }
        Ok(Self {
            biomes: checked,
            prop_kinds,
        })
    }

    /// The first biome whose ranges all contain `fields`.
    ///
    /// # Panics
    ///
    /// Never: [`new`](Self::new) ensures that the last biome accepts every
    /// tile and that every biome has an index.
    #[must_use]
    pub fn classify(&self, fields: &Fields) -> BiomeIndex {
        let position = self
            .biomes
            .iter()
            .position(|biome| biome.accepts(fields))
            .expect("the last biome has no ranges, so it accepts every tile");
        BiomeIndex(u16::try_from(position).expect("a table has fewer than 2^16 biomes"))
    }

    /// The biome at `index`.
    ///
    /// # Panics
    ///
    /// Panics if the table has no biome at `index`.
    #[must_use]
    pub fn biome(&self, index: BiomeIndex) -> &Biome {
        &self.biomes[usize::from(index.0)]
    }

    /// The number of biomes.
    #[must_use]
    pub const fn biome_count(&self) -> usize {
        self.biomes.len()
    }

    /// The prop kind at `index`.
    ///
    /// # Panics
    ///
    /// Panics if the table has no prop kind at `index`.
    #[must_use]
    pub fn prop_kind(&self, index: PropIndex) -> &PropKind {
        &self.prop_kinds[usize::from(index.0)]
    }

    /// The number of prop kinds.
    #[must_use]
    pub const fn prop_kind_count(&self) -> usize {
        self.prop_kinds.len()
    }
}

fn check_prop_kinds(
    definitions: Vec<PropKindDefinition>,
) -> Result<Vec<PropKind>, InvalidBiomeTable> {
    if u16::try_from(definitions.len()).is_err() {
        return Err(InvalidBiomeTable::TooManyPropKinds);
    }
    let mut kinds: Vec<PropKind> = Vec::with_capacity(definitions.len());
    for definition in definitions {
        if kinds.iter().any(|earlier| earlier.name == definition.name) {
            return Err(InvalidBiomeTable::RepeatedName(definition.name));
        }
        let footprint = Footprint::new(definition.footprint).map_err(|error| {
            InvalidBiomeTable::InvalidFootprint {
                kind: definition.name.clone(),
                error,
            }
        })?;
        let movement = Movement::from_definition(definition.movement).ok_or_else(|| {
            InvalidBiomeTable::InvalidPropMovement {
                kind: definition.name.clone(),
            }
        })?;
        let vision_obstruction = VisionObstruction::from_share(definition.vision_obstruction)
            .ok_or_else(|| InvalidBiomeTable::InvalidPropVision {
                kind: definition.name.clone(),
            })?;
        kinds.push(PropKind {
            name: definition.name,
            footprint,
            movement,
            vision_obstruction,
            sprite: definition.sprite,
            layer: definition.layer,
        });
    }
    Ok(kinds)
}

fn check_biome(
    definition: BiomeDefinition,
    prop_kinds: &[PropKind],
) -> Result<Biome, InvalidBiomeTable> {
    let name = definition.name;
    let movement = Movement::from_definition(definition.movement).ok_or_else(|| {
        InvalidBiomeTable::InvalidBiomeMovement {
            biome: name.clone(),
        }
    })?;
    let vision_obstruction = VisionObstruction::from_share(definition.vision_obstruction)
        .ok_or_else(|| InvalidBiomeTable::InvalidBiomeVision {
            biome: name.clone(),
        })?;
    let mut ranges = [const { None }; Field::ALL.len()];
    for (slot, field) in ranges.iter_mut().zip(Field::ALL) {
        let Some(range) = definition.ranges.get(field) else {
            continue;
        };
        let invalid = || InvalidBiomeTable::InvalidRange {
            biome: name.clone(),
            field,
        };
        let start = field.boundary(range.start).ok_or_else(invalid)?;
        let end = field.boundary(range.end).ok_or_else(invalid)?;
        if range.start >= range.end {
            return Err(invalid());
        }
        *slot = Some(start..end);
    }
    let mut props = Vec::with_capacity(definition.props.len());
    for prop in definition.props {
        let position = prop_kinds.iter().position(|kind| kind.name == prop.kind);
        let invalid = |problem| InvalidBiomeTable::InvalidProp {
            biome: name.clone(),
            kind: prop.kind.clone(),
            problem,
        };
        let position = position.ok_or_else(|| invalid(PropProblem::UnknownKind))?;
        if !(0.0..=1.0).contains(&prop.density) {
            return Err(invalid(PropProblem::DensityOutsideZeroToOne));
        }
        if let Some(variation) = prop.variation {
            let highest = prop.density * (1.0 + variation.strength);
            if !(variation.scale_tiles > 0.0 && variation.scale_tiles.is_finite()) {
                return Err(invalid(PropProblem::VariationScaleNotPositive));
            }
            if !((0.0..=1.0).contains(&variation.strength) && highest <= 1.0) {
                return Err(invalid(PropProblem::VariationOutsideZeroToOne));
            }
        }
        props.push(BiomeProp {
            kind: PropIndex(u16::try_from(position).expect("checked above")),
            density: prop.density,
            variation: prop.variation,
        });
    }
    Ok(Biome {
        name,
        ranges,
        map_colour: definition.map_colour,
        ground: definition.ground,
        movement,
        vision_obstruction,
        props,
    })
}

/// Why a biome table was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidBiomeTable {
    /// The table has no biome.
    NoBiomes,
    /// The last biome, named here, has ranges, so some tiles might get no
    /// biome.
    LastBiomeHasRanges(String),
    /// Two biomes, or two prop kinds, have this name.
    RepeatedName(String),
    /// The table has more biomes than a tile can refer to.
    TooManyBiomes,
    /// The table has more prop kinds than a tile can refer to.
    TooManyPropKinds,
    /// A range is empty, or lies outside its field's unit.
    InvalidRange { biome: String, field: Field },
    /// A biome's movement penalty is outside `0.0..=Movement::MAX_PENALTY`.
    InvalidBiomeMovement { biome: String },
    /// A biome's vision obstruction is outside `0.0..=1.0`.
    InvalidBiomeVision { biome: String },
    /// A prop kind of a biome cannot be placed as defined.
    InvalidProp {
        biome: String,
        kind: String,
        problem: PropProblem,
    },
    /// A prop kind's footprint is invalid.
    InvalidFootprint {
        kind: String,
        error: InvalidFootprint,
    },
    /// A prop kind's movement penalty is outside `0.0..=Movement::MAX_PENALTY`.
    InvalidPropMovement { kind: String },
    /// A prop kind's vision obstruction is outside `0.0..=1.0`.
    InvalidPropVision { kind: String },
}

/// What is wrong with a prop kind of a biome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropProblem {
    /// No prop kind has the name.
    UnknownKind,
    /// The density is not between 0 and 1.
    DensityOutsideZeroToOne,
    /// The variation's scale is not a positive number of tiles.
    VariationScaleNotPositive,
    /// The variation could take the chance below 0 or above 1.
    VariationOutsideZeroToOne,
}

impl fmt::Display for InvalidBiomeTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoBiomes => write!(f, "the biome table has no biome"),
            Self::LastBiomeHasRanges(name) => write!(
                f,
                "the last biome, `{name}`, has ranges; it must accept every tile"
            ),
            Self::RepeatedName(name) => write!(f, "the name `{name}` is used twice"),
            Self::TooManyBiomes => write!(f, "the biome table has more than 65,535 biomes"),
            Self::TooManyPropKinds => write!(f, "there are more than 65,535 prop kinds"),
            Self::InvalidRange { biome, field } => write!(
                f,
                "biome `{biome}`: the {field:?} range is empty or outside the field's unit"
            ),
            Self::InvalidBiomeMovement { biome } => write!(
                f,
                "biome `{biome}`: movement penalty must lie in 0.0..={}",
                Movement::MAX_PENALTY
            ),
            Self::InvalidBiomeVision { biome } => write!(
                f,
                "biome `{biome}`: vision obstruction must lie in 0.0..=1.0"
            ),
            Self::InvalidProp {
                biome,
                kind,
                problem,
            } => {
                let problem = match problem {
                    PropProblem::UnknownKind => "no prop kind has this name",
                    PropProblem::DensityOutsideZeroToOne => "the density is not between 0 and 1",
                    PropProblem::VariationScaleNotPositive => {
                        "the variation's scale is not a positive number of tiles"
                    }
                    PropProblem::VariationOutsideZeroToOne => {
                        "the variation could take the chance below 0 or above 1"
                    }
                };
                write!(f, "biome `{biome}`, prop `{kind}`: {problem}")
            }
            Self::InvalidFootprint { kind, error } => write!(f, "prop `{kind}`: {error}"),
            Self::InvalidPropMovement { kind } => write!(
                f,
                "prop `{kind}`: movement penalty must lie in 0.0..={}",
                Movement::MAX_PENALTY
            ),
            Self::InvalidPropVision { kind } => {
                write!(f, "prop `{kind}`: vision obstruction must lie in 0.0..=1.0")
            }
        }
    }
}

impl Error for InvalidBiomeTable {}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::{SEA_LEVEL, temperature_from_celsius};

    fn biome(name: &str, ranges: FieldRanges) -> BiomeDefinition {
        BiomeDefinition {
            name: name.to_owned(),
            ranges,
            map_colour: [0, 0, 0],
            ground: GroundId::new("ground").expect("a valid name"),
            movement: MovementDefinition::CLEAR,
            vision_obstruction: 0.0,
            props: Vec::new(),
        }
    }

    fn fields(elevation: u16, winter_celsius: f64, moisture_share: f64) -> Fields {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "test shares are between 0 and 1"
        )]
        let moisture = (moisture_share * 65_536.0) as u16;
        Fields {
            elevation,
            winter_temperature: temperature_from_celsius(winter_celsius),
            summer_temperature: temperature_from_celsius(20.0),
            moisture,
            vegetation: 0,
        }
    }

    /// Catches classification that ignores the order of the table, ignores a
    /// field, or includes the end of a range. The expected biomes are worked
    /// out by hand from the table.
    #[test]
    fn a_tile_takes_the_first_biome_whose_ranges_contain_its_fields() {
        let table = BiomeTable::new(
            vec![
                biome(
                    "water",
                    FieldRanges {
                        elevation: Some(-1.0..0.0),
                        ..FieldRanges::default()
                    },
                ),
                biome(
                    "cold",
                    FieldRanges {
                        winter_temperature: Some(-150.0..-10.0),
                        ..FieldRanges::default()
                    },
                ),
                biome(
                    "wet",
                    FieldRanges {
                        moisture: Some(0.5..1.0),
                        ..FieldRanges::default()
                    },
                ),
                biome("anything", FieldRanges::default()),
            ],
            Vec::new(),
        )
        .expect("a valid table");
        let land = SEA_LEVEL;
        let cases = [
            (fields(SEA_LEVEL - 1, -20.0, 0.9), 0),
            (fields(land, -20.0, 0.9), 1),
            (fields(land, -10.0, 0.9), 2),
            (fields(land, 5.0, 0.5), 2),
            (fields(land, 5.0, 0.49), 3),
            (fields(u16::MAX, 5.0, 0.99), 2),
        ];
        for (fields, expected) in cases {
            assert_eq!(table.classify(&fields), BiomeIndex(expected), "{fields:?}");
        }
    }

    /// Catches tables that could leave a tile without a biome, and content
    /// errors that would surface later as a panic or a silent misplacement.
    #[test]
    fn rejects_tables_that_cannot_classify_or_place() {
        let any = || biome("any", FieldRanges::default());
        let rock = || PropKindDefinition {
            name: "rock".to_owned(),
            footprint: Vec::new(),
            movement: MovementDefinition::Impassable,
            vision_obstruction: 0.0,
            sprite: SpriteId::new("rock").expect("a valid name"),
            layer: SpriteLayer::Standing,
        };
        let with_prop = |density, variation| BiomeDefinition {
            props: vec![BiomePropDefinition {
                kind: "rock".to_owned(),
                density,
                variation,
            }],
            ..any()
        };
        let reject = |biomes, kinds| BiomeTable::new(biomes, kinds).expect_err("invalid");
        assert_eq!(reject(vec![], vec![]), InvalidBiomeTable::NoBiomes);
        let ranged = biome(
            "ranged",
            FieldRanges {
                moisture: Some(0.0..1.0),
                ..FieldRanges::default()
            },
        );
        assert_eq!(
            reject(vec![any(), ranged.clone()], vec![]),
            InvalidBiomeTable::LastBiomeHasRanges("ranged".to_owned())
        );
        assert!(BiomeTable::new(vec![ranged, any()], vec![]).is_ok());
        for bad in [0.5..0.5, -0.1..0.5, 0.2..1.1, f64::NAN..0.5] {
            let invalid = biome(
                "bad",
                FieldRanges {
                    vegetation: Some(bad),
                    ..FieldRanges::default()
                },
            );
            assert_eq!(
                reject(vec![invalid, any()], vec![]),
                InvalidBiomeTable::InvalidRange {
                    biome: "bad".to_owned(),
                    field: Field::Vegetation
                }
            );
        }
        assert_eq!(
            reject(vec![any(), any()], vec![]),
            InvalidBiomeTable::RepeatedName("any".to_owned())
        );
        let problem = |biomes, kinds| match reject(biomes, kinds) {
            InvalidBiomeTable::InvalidProp { problem, .. } => problem,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            problem(vec![with_prop(0.1, None)], vec![]),
            PropProblem::UnknownKind
        );
        assert_eq!(
            problem(vec![with_prop(1.2, None)], vec![rock()]),
            PropProblem::DensityOutsideZeroToOne
        );
        let variation = |scale_tiles, strength| {
            Some(Variation {
                scale_tiles,
                strength,
            })
        };
        assert_eq!(
            problem(vec![with_prop(0.6, variation(8.0, 0.8))], vec![rock()]),
            PropProblem::VariationOutsideZeroToOne
        );
        assert_eq!(
            problem(vec![with_prop(0.1, variation(8.0, 1.5))], vec![rock()]),
            PropProblem::VariationOutsideZeroToOne
        );
        assert_eq!(
            problem(vec![with_prop(0.1, variation(0.0, 0.5))], vec![rock()]),
            PropProblem::VariationScaleNotPositive
        );
        assert!(BiomeTable::new(vec![with_prop(0.5, variation(8.0, 1.0))], vec![rock()]).is_ok());
    }

    /// Catches out-of-range movement penalties or vision obstructions on
    /// biomes or prop kinds silently slipping into a validated table.
    #[test]
    fn rejects_invalid_movement_and_vision_properties() {
        let any = || biome("any", FieldRanges::default());
        let rock = || PropKindDefinition {
            name: "rock".to_owned(),
            footprint: Vec::new(),
            movement: MovementDefinition::Impassable,
            vision_obstruction: 0.0,
            sprite: SpriteId::new("rock").expect("a valid name"),
            layer: SpriteLayer::Standing,
        };
        let reject = |biomes, kinds| BiomeTable::new(biomes, kinds).expect_err("invalid");
        assert_eq!(
            reject(
                vec![BiomeDefinition {
                    movement: MovementDefinition::Passable(-0.2),
                    ..any()
                }],
                vec![]
            ),
            InvalidBiomeTable::InvalidBiomeMovement {
                biome: "any".to_owned()
            }
        );
        assert_eq!(
            reject(
                vec![BiomeDefinition {
                    vision_obstruction: 1.5,
                    ..any()
                }],
                vec![]
            ),
            InvalidBiomeTable::InvalidBiomeVision {
                biome: "any".to_owned()
            }
        );
        assert_eq!(
            reject(
                vec![any()],
                vec![PropKindDefinition {
                    movement: MovementDefinition::Passable(3.0),
                    ..rock()
                }]
            ),
            InvalidBiomeTable::InvalidPropMovement {
                kind: "rock".to_owned()
            }
        );
        assert_eq!(
            reject(
                vec![any()],
                vec![PropKindDefinition {
                    vision_obstruction: -0.1,
                    ..rock()
                }]
            ),
            InvalidBiomeTable::InvalidPropVision {
                kind: "rock".to_owned()
            }
        );
    }
}
