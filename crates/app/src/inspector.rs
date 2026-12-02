//! The tile inspector: what the terrain holds at one tile, for the debug
//! overlay to show.

use expanse_core::grid::TilePos;
use expanse_core::time::{Date, Season};
use expanse_render::{SeasonalStyle, TileSeasonMode};
use expanse_terrain::{
    BiomeIndex, ChunkPos, Fields, Latitude, Movement, PropCell, PropIndex, Terrain,
    VisionObstruction, season_at, temperature_at,
};

/// What the terrain holds at one tile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileReport {
    /// The tile, canonical.
    pub tile: TilePos,
    /// The chunk that holds the tile.
    pub chunk: ChunkPos,
    /// The latitude of the tile's row, if the space has one.
    pub latitude: Option<Latitude>,
    /// The tile's local season at the inspected date, if the space has latitudes.
    pub season: Option<Season>,
    /// The tile's current temperature in degrees Celsius, if the space has
    /// latitudes.
    pub temperature_celsius: Option<f64>,
    /// Whether the tile is seasonless: its swing is below the threshold under
    /// which its art shows one variant all year.
    pub seasonless: bool,
    pub fields: Fields,
    pub biome: BiomeIndex,
    /// Effective movement on this tile (biome combined with any prop).
    pub movement: Movement,
    /// Effective vision obstruction on this tile (biome combined with any prop).
    pub vision_obstruction: VisionObstruction,
    pub prop: PropReport,
}

/// What a tile holds of a prop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropReport {
    /// No prop.
    None,
    /// The anchor of a prop of this kind.
    Anchor(PropIndex),
    /// Another tile of a prop's footprint.
    Part {
        /// The prop's kind, from its anchor, or `None` if the anchor holds no
        /// prop, which a valid terrain never allows.
        kind: Option<PropIndex>,
        /// The anchor, canonical.
        anchor: TilePos,
    },
}

/// What `terrain` holds at `tile` on `date`, wrapping across the seam, or
/// `None` beyond the north and south edges.
#[must_use]
pub fn inspect(
    terrain: &Terrain,
    tile: TilePos,
    date: Date,
    seasonal: SeasonalStyle,
) -> Option<TileReport> {
    let grid = terrain.grid();
    let tile = grid.canonical(tile)?;
    let held = terrain.tile(tile)?;
    let latitude = terrain.row_latitude(tile.y);
    let season = latitude.map(|lat| season_at(lat, date.season()));
    let temperature_celsius = latitude.map(|lat| temperature_at(&held.fields, lat, date));
    let seasonless = seasonal.mode(&held.fields, latitude) == TileSeasonMode::Seasonless;
    let prop = match held.prop() {
        PropCell::Empty => PropReport::None,
        PropCell::Anchor(kind) => PropReport::Anchor(kind),
        PropCell::Part(back) => {
            let anchor = grid.translate(tile, back.into())?;
            let kind = match terrain.tile(anchor).map(expanse_terrain::Tile::prop) {
                Some(PropCell::Anchor(kind)) => Some(kind),
                _ => None,
            };
            PropReport::Part { kind, anchor }
        }
    };
    Some(TileReport {
        tile,
        chunk: terrain.chunk_containing(tile)?,
        latitude,
        season,
        temperature_celsius,
        seasonless,
        fields: held.fields,
        biome: held.biome,
        movement: held.movement(),
        vision_obstruction: held.vision_obstruction(),
        prop,
    })
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use expanse_core::grid::TileOffset;
    use expanse_core::time::{Calendar, Tick};
    use expanse_terrain::{CHUNK_SIZE, Footprint, Tile, temperature_from_celsius};

    use super::*;

    fn test_date() -> Date {
        Calendar::new(10, 10, Season::Spring)
            .expect("valid calendar")
            .date(Tick::ZERO)
    }

    fn test_seasonal() -> SeasonalStyle {
        SeasonalStyle {
            seasonless_swing_threshold_celsius: 10.0,
            seasonless_variant: Season::Summer,
        }
    }

    /// Catches a footprint tile reported with its own position as the
    /// anchor, an anchor beyond the seam instead of canonical, or a kind
    /// read from the wrong tile. The prop is anchored on the east edge and
    /// reaches across the seam.
    #[test]
    fn a_footprint_tile_across_the_seam_reports_its_anchor_and_kind() {
        let fields = Fields {
            elevation: 0,
            winter_temperature: 0,
            summer_temperature: 0,
            moisture: 0,
            vegetation: 0,
        };
        let mut terrain = Terrain::new(2, 1, |_| {
            Tile::new(
                fields,
                BiomeIndex(0),
                Movement::CLEAR,
                VisionObstruction::NONE,
            )
        })
        .expect("a terrain with tiles");
        let east_edge = terrain.grid().width() - 1;
        let anchor = TilePos::new(east_edge, 3);
        let footprint = Footprint::new([TileOffset::new(1, 0)]).expect("a valid footprint");
        let slow = Movement::from_penalty_percent(50).expect("valid");
        let vision = VisionObstruction::from_percent(40).expect("valid");
        terrain
            .place_prop(anchor, PropIndex(5), &footprint, slow, vision)
            .expect("free tiles");

        let date = test_date();
        let seasonal = test_seasonal();
        let part = inspect(&terrain, TilePos::new(0, 3), date, seasonal).expect("a tile");
        assert_eq!(
            part.prop,
            PropReport::Part {
                kind: Some(PropIndex(5)),
                anchor,
            }
        );
        assert_eq!(part.movement, slow);
        assert_eq!(part.vision_obstruction, vision);
        assert_eq!(part.season, None);
        assert_eq!(part.temperature_celsius, None);
        let anchor_report = inspect(&terrain, TilePos::new(-1, 3), date, seasonal).expect("a tile");
        assert_eq!(anchor_report.tile, anchor);
        assert_eq!(anchor_report.chunk, ChunkPos { x: 1, y: 0 });
        assert_eq!(anchor_report.prop, PropReport::Anchor(PropIndex(5)));
        assert_eq!(
            inspect(&terrain, TilePos::new(0, CHUNK_SIZE), date, seasonal),
            None
        );
    }

    /// Catches an inspector that uses the calendar season without flipping
    /// south of the equator, reports wrong temperature, or ignores the
    /// seasonless swing threshold.
    #[test]
    fn inspector_reports_local_season_temperature_and_seasonless_flag() {
        let high_swing = Fields {
            elevation: 0,
            winter_temperature: temperature_from_celsius(-10.0),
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
        latitudes[1] = Latitude::from_degrees(-30.0).expect("valid");
        latitudes[2] = Latitude::from_degrees(-5.0).expect("valid");
        let terrain = Terrain::new(1, 1, |pos| {
            let fields = if pos.y == 2 { low_swing } else { high_swing };
            Tile::new(
                fields,
                BiomeIndex(0),
                Movement::CLEAR,
                VisionObstruction::NONE,
            )
        })
        .expect("valid terrain")
        .with_row_latitudes(latitudes);

        // Midsummer in the northern hemisphere: day 15 of 40 (3/8 of the year).
        let calendar = Calendar::new(10, 10, Season::Spring).expect("valid");
        let midsummer_north = calendar.date(Tick::new(150));
        let seasonal = test_seasonal();

        let north = inspect(&terrain, TilePos::new(0, 0), midsummer_north, seasonal).expect("tile");
        assert_eq!(north.season, Some(Season::Summer));
        assert!(!north.seasonless);
        assert!(
            (north.temperature_celsius.expect("has temp") - 20.0).abs() < 0.05,
            "north midsummer: {:?}",
            north.temperature_celsius
        );

        let south = inspect(&terrain, TilePos::new(0, 1), midsummer_north, seasonal).expect("tile");
        assert_eq!(south.season, Some(Season::Winter));
        assert!(!south.seasonless);
        assert!(
            (south.temperature_celsius.expect("has temp") + 10.0).abs() < 0.05,
            "south midwinter: {:?}",
            south.temperature_celsius
        );

        let tropics =
            inspect(&terrain, TilePos::new(0, 2), midsummer_north, seasonal).expect("tile");
        assert_eq!(tropics.season, Some(Season::Winter));
        assert!(tropics.seasonless);
    }
}
