//! The content's art: every logical ID that the content names, resolved
//! against a cooked container when the game loads.
//!
//! Resolving checks everything at once and names every problem, so a missing
//! asset never shows up later as wrong art or a panic while drawing.

use std::error::Error;
use std::fmt;

use expanse_assets::{Container, GroundIndex, Region, SEASONS, SpriteIndex};
use expanse_core::asset::{GroundId, SpriteId};
use expanse_core::grid::TilePos;
use expanse_core::hash::FixedHashMap;
use expanse_core::time::Season;
use expanse_terrain::{BiomeTable, Fields, Latitude, PropIndex, SpriteLayer, Terrain};

/// How seasonal art variants respond to climate across latitudes.
///
/// This is the only place that decides which seasonal variant a tile shows:
/// [`mode`](Self::mode) classifies the tile from its climate, and
/// [`variant`](Self::variant) picks the variant for a mode and calendar season.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeasonalStyle {
    /// Tiles whose seasonal swing (`summer - winter`), in degrees Celsius, is
    /// below this threshold are seasonless: they show
    /// [`seasonless_variant`](Self::seasonless_variant) all year.
    pub seasonless_swing_threshold_celsius: f64,
    /// The seasonal variant that seasonless tiles show all year.
    pub seasonless_variant: Season,
}

impl SeasonalStyle {
    /// How a tile with `fields`, in a row at `latitude`, chooses its seasonal
    /// variant. A tile without a latitude follows the calendar.
    #[must_use]
    pub fn mode(self, fields: &Fields, latitude: Option<Latitude>) -> TileSeasonMode {
        if fields.temperature_swing_celsius() < self.seasonless_swing_threshold_celsius {
            TileSeasonMode::Seasonless
        } else if latitude.is_some_and(Latitude::is_south) {
            TileSeasonMode::South
        } else {
            TileSeasonMode::North
        }
    }

    /// The variant that a tile in `mode` shows when the calendar is in
    /// `calendar_season`.
    #[must_use]
    pub const fn variant(self, mode: TileSeasonMode, calendar_season: Season) -> Season {
        match mode {
            TileSeasonMode::North => calendar_season,
            TileSeasonMode::South => calendar_season.opposite(),
            TileSeasonMode::Seasonless => self.seasonless_variant,
        }
    }
}

/// How a tile selects its seasonal art variant, decided by
/// [`SeasonalStyle::mode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileSeasonMode {
    /// Uses the calendar season as-is (equator and northern hemisphere).
    North,
    /// Uses the opposite season (southern hemisphere).
    South,
    /// Always uses the style's seasonless variant (swing below the style's
    /// threshold).
    Seasonless,
}

impl TileSeasonMode {
    /// Every mode, in the order of its [`code`](Self::code).
    pub(crate) const ALL: [Self; 3] = [Self::North, Self::South, Self::Seasonless];

    /// The mode's code on the GPU: bits `16..=17` of a terrain instance's
    /// `block_and_flags`, and the mode's slot in the terrain shader's season
    /// uniform.
    pub(crate) const fn code(self) -> u32 {
        match self {
            Self::North => 0,
            Self::South => 1,
            Self::Seasonless => 2,
        }
    }
}

/// The logical asset IDs and seasonal rules that presentation needs beyond
/// the biome table.
#[derive(Debug, Clone, PartialEq)]
pub struct AssetContent {
    /// The grounds, from the lowest to the highest. Where two grounds meet,
    /// the edge is drawn on the higher one. Every biome's ground is listed.
    pub drawing_order: Vec<GroundId>,
    /// Stand-in: replaced by the species content of the first actors in M2.
    ///
    /// The sprite of the wandering placeholder entity.
    pub wanderer_sprite: SpriteId,
    /// How seasonal art variants are chosen from tile climate.
    pub seasonal: SeasonalStyle,
}

/// A ground's place in the drawing order: higher grounds are drawn over lower
/// ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GroundRank(pub u16);

/// Index of a ground or ground-pair blob block in [`Assets::ground_blocks`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockId(pub u16);

/// One ground or ground-pair blob block, resolved for GPU lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroundBlock {
    /// The atlas page holding every variant and frame of this block.
    pub atlas: u16,
    /// The top-left pixel (inside padding) of the first frame of each
    /// seasonal variant. Assets with a single variant repeat it in every slot.
    pub variant_origins: [[u32; 2]; SEASONS],
}

/// Resolved sprite and draw layer for one prop kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropSprite {
    pub sprite: SpriteIndex,
    pub layer: SpriteLayer,
}

/// The content's art, resolved against a container.
#[derive(Debug)]
pub struct Assets {
    container: Container,
    /// For each ground rank, its ground in the container.
    grounds: Vec<GroundIndex>,
    /// For each biome, the rank of its ground.
    biome_grounds: Vec<GroundRank>,
    /// Every ground block (at `BlockId(rank.0)`) followed by any applicable
    /// ground-pair blocks.
    ground_blocks: Vec<GroundBlock>,
    /// Pair override blocks, keyed by `(higher, lower)`.
    pair_blocks: FixedHashMap<(GroundRank, GroundRank), BlockId>,
    /// For each prop kind, its sprite and vertical draw layer.
    prop_sprites: Vec<PropSprite>,
    wanderer_sprite: SpriteIndex,
    seasonal: SeasonalStyle,
}

impl Assets {
    /// Resolves every logical ID that `table` and `content` name against
    /// `container`.
    ///
    /// # Errors
    ///
    /// Returns every problem found: an ID the container lacks, a biome whose
    /// ground is not in the drawing order, or a ground listed twice there.
    ///
    /// # Panics
    ///
    /// Never: a biome table holds fewer than 2^16 biomes, so its grounds fit
    /// in a rank.
    pub fn resolve(
        container: Container,
        table: &BiomeTable,
        content: &AssetContent,
    ) -> Result<Self, MissingAssets> {
        let mut problems = Vec::new();
        for (rank, ground) in content.drawing_order.iter().enumerate() {
            if content.drawing_order[..rank].contains(ground) {
                problems.push(AssetProblem::RepeatedInDrawingOrder(ground.clone()));
            }
        }
        let grounds: Vec<GroundIndex> = content
            .drawing_order
            .iter()
            .filter_map(|ground| {
                let index = container.ground_index(ground);
                if index.is_none() {
                    problems.push(AssetProblem::MissingGround {
                        named_by: "the drawing order".to_owned(),
                        id: ground.clone(),
                    });
                }
                index
            })
            .collect();
        let biome_grounds: Vec<GroundRank> = (0..table.biome_count())
            .filter_map(|index| {
                let biome = table.biome(expanse_terrain::BiomeIndex(
                    u16::try_from(index).expect("a table has fewer than 2^16 biomes"),
                ));
                let rank = content
                    .drawing_order
                    .iter()
                    .position(|ground| ground == biome.ground());
                if rank.is_none() {
                    problems.push(AssetProblem::NotInDrawingOrder {
                        biome: biome.name().to_owned(),
                        ground: biome.ground().clone(),
                    });
                }
                rank.map(|rank| GroundRank(u16::try_from(rank).expect("fewer than 2^16 grounds")))
            })
            .collect();
        let mut sprite = |named_by: String, id: &SpriteId| {
            let index = container.sprite_index(id);
            if index.is_none() {
                problems.push(AssetProblem::MissingSprite {
                    named_by,
                    id: id.clone(),
                });
            }
            index
        };
        let prop_sprites: Vec<PropSprite> = (0..table.prop_kind_count())
            .filter_map(|index| {
                let kind = table.prop_kind(PropIndex(
                    u16::try_from(index).expect("a table has fewer than 2^16 prop kinds"),
                ));
                sprite(format!("prop kind `{}`", kind.name()), kind.sprite()).map(|sprite| {
                    PropSprite {
                        sprite,
                        layer: kind.layer(),
                    }
                })
            })
            .collect();
        let wanderer_sprite = sprite("the wanderer".to_owned(), &content.wanderer_sprite);
        let threshold = content.seasonal.seasonless_swing_threshold_celsius;
        if !threshold.is_finite() || threshold < 0.0 {
            problems.push(AssetProblem::InvalidSeasonalThreshold);
        }

        match wanderer_sprite {
            Some(wanderer_sprite) if problems.is_empty() => {
                let (ground_blocks, pair_blocks) = resolve_ground_blocks(&container, &grounds);
                Ok(Self {
                    container,
                    grounds,
                    biome_grounds,
                    ground_blocks,
                    pair_blocks,
                    prop_sprites,
                    wanderer_sprite,
                    seasonal: content.seasonal,
                })
            }
            _ => Err(MissingAssets { problems }),
        }
    }

    /// The container the art comes from.
    #[must_use]
    pub const fn container(&self) -> &Container {
        &self.container
    }

    /// The container's ground at `rank`.
    #[must_use]
    pub fn ground(&self, rank: GroundRank) -> GroundIndex {
        self.grounds[usize::from(rank.0)]
    }

    /// The rank of a biome's ground.
    #[must_use]
    pub fn biome_ground(&self, biome: expanse_terrain::BiomeIndex) -> GroundRank {
        self.biome_grounds[usize::from(biome.0)]
    }

    /// Every resolved ground and ground-pair block, indexed by [`BlockId`].
    #[must_use]
    pub fn ground_blocks(&self) -> &[GroundBlock] {
        &self.ground_blocks
    }

    /// The block of `rank` itself (used for the base layer or when no pair
    /// overrides it).
    #[must_use]
    pub const fn ground_block(&self, rank: GroundRank) -> BlockId {
        BlockId(rank.0)
    }

    /// The block to draw for `higher` immediately over `lower`: the pair's
    /// block if the container provides one, otherwise `higher`'s own block.
    #[must_use]
    pub fn layer_block(&self, higher: GroundRank, lower: GroundRank) -> BlockId {
        self.pair_blocks
            .get(&(higher, lower))
            .copied()
            .unwrap_or_else(|| self.ground_block(higher))
    }

    /// The resolved metadata for `block`.
    #[must_use]
    pub fn block(&self, block: BlockId) -> GroundBlock {
        self.ground_blocks[usize::from(block.0)]
    }

    /// The resolved sprite and draw layer of a prop kind.
    #[must_use]
    pub fn prop_sprite(&self, kind: PropIndex) -> PropSprite {
        self.prop_sprites[usize::from(kind.0)]
    }

    /// The sprite of the wandering placeholder entity.
    #[must_use]
    pub const fn wanderer_sprite(&self) -> SpriteIndex {
        self.wanderer_sprite
    }

    /// The seasonal variant rules supplied by content.
    #[must_use]
    pub const fn seasonal_style(&self) -> SeasonalStyle {
        self.seasonal
    }

    /// How the tile at `pos` chooses its seasonal variant from the calendar
    /// season, wrapping across the seam. A tile beyond the north or south
    /// edge follows the calendar.
    #[must_use]
    pub fn tile_season_mode(&self, terrain: &Terrain, pos: TilePos) -> TileSeasonMode {
        terrain.tile(pos).map_or(TileSeasonMode::North, |tile| {
            self.seasonal
                .mode(&tile.fields, terrain.row_latitude(pos.y))
        })
    }

    /// The seasonal variant that the tile at `pos` shows when the calendar is
    /// in `calendar_season`, wrapping across the seam.
    #[must_use]
    pub fn tile_variant(&self, terrain: &Terrain, pos: TilePos, calendar_season: Season) -> Season {
        self.seasonal
            .variant(self.tile_season_mode(terrain, pos), calendar_season)
    }
}

fn resolve_ground_blocks(
    container: &Container,
    grounds: &[GroundIndex],
) -> (
    Vec<GroundBlock>,
    FixedHashMap<(GroundRank, GroundRank), BlockId>,
) {
    let mut rank_of = FixedHashMap::default();
    let mut blocks = Vec::with_capacity(grounds.len() + container.ground_pairs().len());
    for (rank, &ground_index) in grounds.iter().enumerate() {
        let rank = GroundRank(u16::try_from(rank).expect("fewer than 2^16 grounds"));
        rank_of.insert(ground_index, rank);
        let entry = container.ground(ground_index);
        blocks.push(ground_block_from_variants(entry.atlas(), entry.variants()));
    }
    let mut pair_blocks = FixedHashMap::default();
    for pair in container.ground_pairs() {
        let (Some(&higher), Some(&lower)) =
            (rank_of.get(&pair.higher()), rank_of.get(&pair.lower()))
        else {
            continue;
        };
        if higher <= lower {
            continue;
        }
        let id = BlockId(u16::try_from(blocks.len()).expect("grounds plus pairs fit in u16"));
        blocks.push(ground_block_from_variants(pair.atlas(), pair.variants()));
        pair_blocks.insert((higher, lower), id);
    }
    (blocks, pair_blocks)
}

fn ground_block_from_variants(atlas: u16, variants: &[Vec<Region>]) -> GroundBlock {
    let origin = |variant: usize| {
        let region = variants[variant][0];
        [region.x, region.y]
    };
    let variant_origins = if variants.len() == 1 {
        [origin(0); SEASONS]
    } else {
        std::array::from_fn(origin)
    };
    GroundBlock {
        atlas,
        variant_origins,
    }
}

/// A logical ID that cannot be resolved, or invalid seasonal configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetProblem {
    /// Content names a ground the container lacks.
    MissingGround { named_by: String, id: GroundId },
    /// Content names a sprite the container lacks.
    MissingSprite { named_by: String, id: SpriteId },
    /// A biome's ground is not in the drawing order.
    NotInDrawingOrder { biome: String, ground: GroundId },
    /// The drawing order lists a ground twice.
    RepeatedInDrawingOrder(GroundId),
    /// The seasonless swing threshold is negative or not finite.
    InvalidSeasonalThreshold,
}

impl fmt::Display for AssetProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingGround { named_by, id } => {
                write!(
                    f,
                    "{named_by} names ground `{id}`, which the container lacks"
                )
            }
            Self::MissingSprite { named_by, id } => {
                write!(
                    f,
                    "{named_by} names sprite `{id}`, which the container lacks"
                )
            }
            Self::NotInDrawingOrder { biome, ground } => write!(
                f,
                "biome `{biome}` has ground `{ground}`, which the drawing order does not list"
            ),
            Self::RepeatedInDrawingOrder(ground) => {
                write!(f, "the drawing order lists `{ground}` twice")
            }
            Self::InvalidSeasonalThreshold => {
                write!(
                    f,
                    "seasonless swing threshold must be finite and non-negative"
                )
            }
        }
    }
}

/// Every logical ID that could not be resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingAssets {
    pub problems: Vec<AssetProblem>,
}

impl fmt::Display for MissingAssets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the content does not match the cooked assets:")?;
        for problem in &self.problems {
            write!(f, "\n  - {problem}")?;
        }
        Ok(())
    }
}

impl Error for MissingAssets {}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use expanse_assets::{GroundEntry, PADDING, SpriteEntry};
    use expanse_terrain::{
        BiomeDefinition, BiomeIndex, CHUNK_SIZE, FieldRanges, Fields, Movement, MovementDefinition,
        PropKindDefinition, Tile, VisionObstruction, temperature_from_celsius,
    };

    use super::*;

    fn ground_id(name: &str) -> GroundId {
        GroundId::new(name).expect("a valid name")
    }

    fn sprite(name: &str) -> SpriteId {
        SpriteId::new(name).expect("a valid name")
    }

    /// A container holding the ground `grass` and the sprite `walker`.
    fn container() -> Container {
        let region = Region {
            atlas: 0,
            x: PADDING,
            y: PADDING,
        };
        Container::new(
            Vec::new(),
            vec![GroundEntry::new(ground_id("grass"), vec![vec![region]])],
            Vec::new(),
            vec![SpriteEntry::new(
                sprite("walker"),
                [16, 16],
                [0, 0],
                vec![vec![region]],
            )],
        )
    }

    /// One biome on `ground`, with one prop kind drawn as `prop`.
    fn table(ground: &str, prop: &str) -> BiomeTable {
        BiomeTable::new(
            vec![BiomeDefinition {
                name: "plain".to_owned(),
                ranges: FieldRanges::default(),
                map_colour: [0, 0, 0],
                ground: ground_id(ground),
                movement: MovementDefinition::CLEAR,
                vision_obstruction: 0.0,
                props: Vec::new(),
            }],
            vec![PropKindDefinition {
                name: "stone".to_owned(),
                footprint: Vec::new(),
                movement: MovementDefinition::Impassable,
                vision_obstruction: 0.0,
                sprite: sprite(prop),
                layer: SpriteLayer::Standing,
            }],
        )
        .expect("a valid table")
    }

    fn content(drawing_order: &[&str]) -> AssetContent {
        AssetContent {
            drawing_order: drawing_order.iter().map(|name| ground_id(name)).collect(),
            wanderer_sprite: sprite("walker"),
            seasonal: SeasonalStyle {
                seasonless_swing_threshold_celsius: 10.0,
                seasonless_variant: Season::Summer,
            },
        }
    }

    /// Catches content that names art the container lacks, or a ground left
    /// out of the drawing order, reaching the renderer, where it would draw
    /// the wrong art or panic. Every problem is reported, not only the first.
    #[test]
    fn every_unresolved_asset_is_reported() {
        let mismatched = table("sand", "pebble");
        let result = Assets::resolve(container(), &mismatched, &content(&["grass", "mud"]));
        let problems = result.expect_err("content names missing art").problems;
        assert_eq!(
            problems,
            vec![
                AssetProblem::MissingGround {
                    named_by: "the drawing order".to_owned(),
                    id: ground_id("mud"),
                },
                AssetProblem::NotInDrawingOrder {
                    biome: "plain".to_owned(),
                    ground: ground_id("sand"),
                },
                AssetProblem::MissingSprite {
                    named_by: "prop kind `stone`".to_owned(),
                    id: sprite("pebble"),
                },
            ]
        );

        let matching = table("grass", "walker");
        assert!(Assets::resolve(container(), &matching, &content(&["grass"])).is_ok());
    }

    /// Catches a seasonal mode that ignores the southern hemisphere, fails to
    /// lock low-swing tiles to the seasonless variant, or accepts invalid
    /// thresholds.
    #[test]
    fn tile_season_mode_respects_hemisphere_and_seasonless_threshold() {
        let matching = table("grass", "walker");
        for bad in [-1.0, f64::NAN] {
            let mut invalid = content(&["grass"]);
            invalid.seasonal.seasonless_swing_threshold_celsius = bad;
            let problems = Assets::resolve(container(), &matching, &invalid)
                .expect_err("invalid threshold")
                .problems;
            assert_eq!(problems, vec![AssetProblem::InvalidSeasonalThreshold]);
        }

        let assets =
            Assets::resolve(container(), &matching, &content(&["grass"])).expect("valid assets");
        let high_swing = Fields {
            elevation: 0,
            winter_temperature: temperature_from_celsius(0.0),
            summer_temperature: temperature_from_celsius(20.0),
            moisture: 0,
            vegetation: 0,
        };
        let low_swing = Fields {
            elevation: 0,
            winter_temperature: temperature_from_celsius(24.0),
            summer_temperature: temperature_from_celsius(28.0),
            moisture: 0,
            vegetation: 0,
        };
        let mut latitudes = vec![
            Latitude::from_degrees(30.0).expect("valid");
            usize::try_from(CHUNK_SIZE).expect("fits")
        ];
        latitudes[1] = Latitude::EQUATOR;
        latitudes[2] = Latitude::from_degrees(-30.0).expect("valid");
        latitudes[3] = Latitude::from_degrees(-10.0).expect("valid");
        let terrain = Terrain::new(1, 1, |pos| {
            let fields = if pos.y == 3 { low_swing } else { high_swing };
            Tile::new(
                fields,
                BiomeIndex(0),
                Movement::CLEAR,
                VisionObstruction::NONE,
            )
        })
        .expect("valid terrain")
        .with_row_latitudes(latitudes);

        assert_eq!(
            assets.tile_season_mode(&terrain, TilePos::new(0, 0)),
            TileSeasonMode::North
        );
        assert_eq!(
            assets.tile_season_mode(&terrain, TilePos::new(0, 1)),
            TileSeasonMode::North
        );
        assert_eq!(
            assets.tile_season_mode(&terrain, TilePos::new(0, 2)),
            TileSeasonMode::South
        );
        // Row 3 is in the southern hemisphere, yet low swing keeps it seasonless.
        assert_eq!(
            assets.tile_season_mode(&terrain, TilePos::new(0, 3)),
            TileSeasonMode::Seasonless
        );
        let style = assets.seasonal_style();
        assert_eq!(
            style.variant(TileSeasonMode::North, Season::Spring),
            Season::Spring
        );
        assert_eq!(
            style.variant(TileSeasonMode::South, Season::Spring),
            Season::Autumn
        );
        assert_eq!(
            style.variant(TileSeasonMode::Seasonless, Season::Winter),
            Season::Summer
        );
    }
}
