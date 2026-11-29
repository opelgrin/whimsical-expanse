//! The terrain of the whole world, stored in shared chunks.

use std::fmt;
use std::sync::{Arc, Weak};

use expanse_core::grid::{Grid, TilePos};
use expanse_core::region::Regions;
use rayon::prelude::*;

use crate::climate::Latitude;
use crate::prop::{Footprint, Movement, PlacementError, VisionObstruction};
use crate::tile::{BiomeIndex, PropCell, PropIndex, Tile};

/// The width and height of a chunk, in tiles.
///
/// A power of two. Chunks are a storage unit, so storage, level of detail and
/// navigation regions are what could argue for another size than 32.
pub const CHUNK_SIZE: i32 = 32;

/// A chunk, by its column and row of chunks. Chunk `(0, 0)` holds the tiles
/// from `(0, 0)` to `(CHUNK_SIZE - 1, CHUNK_SIZE - 1)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChunkPos {
    pub x: i32,
    pub y: i32,
}

impl ChunkPos {
    /// The chunk's tile with the smallest coordinates.
    #[must_use]
    pub const fn origin(self) -> TilePos {
        TilePos::new(self.x * CHUNK_SIZE, self.y * CHUNK_SIZE)
    }

    /// The chunk holding a canonical tile.
    const fn of(tile: TilePos) -> Self {
        Self {
            x: tile.x / CHUNK_SIZE,
            y: tile.y / CHUNK_SIZE,
        }
    }
}

/// A square block of tiles, row by row.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Chunk {
    tiles: Box<[Tile]>,
}

/// An opaque identity for one version of a chunk.
///
/// Two stamps compare equal if and only if they came from the same shared
/// chunk allocation, so copy-on-write edits invalidate cached data derived
/// from that chunk without pinning the old tiles in memory.
#[derive(Clone)]
pub struct ChunkStamp(Weak<Chunk>);

impl PartialEq for ChunkStamp {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ChunkStamp {}

impl fmt::Debug for ChunkStamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ChunkStamp").field(&self.0.as_ptr()).finish()
    }
}

/// The terrain of a space: every tile, in chunks, and the latitude of each
/// row if the space has one.
///
/// Each chunk sits behind a shared pointer, and so does the list of chunks.
/// Cloning the terrain therefore copies two pointers, whatever its size, and
/// a clone never sees later changes. A change copies only the chunks it
/// touches, and the list of pointers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Terrain {
    grid: Grid,
    world_width_chunks: i32,
    /// Row by row.
    chunks: Arc<Vec<Arc<Chunk>>>,
    /// The latitude of each row, from the north edge, if the space has one.
    row_latitudes: Option<Arc<[Latitude]>>,
}

impl Terrain {
    /// The grid of a terrain `world_width_chunks` by `world_height_chunks`
    /// chunks, or `None` if it would have no tiles.
    #[must_use]
    pub fn grid_for(world_width_chunks: u16, world_height_chunks: u16) -> Option<Grid> {
        Grid::new(
            i32::from(world_width_chunks) * CHUNK_SIZE,
            i32::from(world_height_chunks) * CHUNK_SIZE,
        )
    }

    /// A terrain of `world_width_chunks` by `world_height_chunks` chunks, or `None` if it
    /// would have no tiles.
    ///
    /// `fill` gives each tile, called once for every canonical position, in
    /// parallel and in no particular order. Tiles start without props;
    /// [`place_prop`](Self::place_prop) adds them.
    pub fn new(
        world_width_chunks: u16,
        world_height_chunks: u16,
        fill: impl Fn(TilePos) -> Tile + Sync,
    ) -> Option<Self> {
        let grid = Self::grid_for(world_width_chunks, world_height_chunks)?;
        let world_width_chunks = i32::from(world_width_chunks);
        let world_height_chunks = i32::from(world_height_chunks);
        let chunks = (0..world_height_chunks)
            .into_par_iter()
            .flat_map_iter(|y| (0..world_width_chunks).map(move |x| ChunkPos { x, y }))
            .map(|chunk| {
                let origin = chunk.origin();
                let tiles = (0..CHUNK_SIZE)
                    .flat_map(|y| (0..CHUNK_SIZE).map(move |x| TilePos::new(x, y)))
                    .map(|local| fill(TilePos::new(origin.x + local.x, origin.y + local.y)))
                    .collect();
                Arc::new(Chunk { tiles })
            })
            .collect();
        Some(Self {
            grid,
            world_width_chunks,
            chunks: Arc::new(chunks),
            row_latitudes: None,
        })
    }

    /// The same terrain, with `latitudes` as the latitude of each row, from
    /// the north edge.
    ///
    /// # Panics
    ///
    /// Panics unless there is one latitude per row.
    #[must_use]
    pub fn with_row_latitudes(mut self, latitudes: Vec<Latitude>) -> Self {
        assert_eq!(
            latitudes.len(),
            usize::try_from(self.grid.height()).expect("a positive height"),
            "one latitude per row"
        );
        self.row_latitudes = Some(latitudes.into());
        self
    }

    /// The latitude of row `y`, or `None` if the space has no latitude or the
    /// row lies beyond the north or south edge.
    #[must_use]
    pub fn row_latitude(&self, y: i32) -> Option<Latitude> {
        let latitudes = self.row_latitudes.as_ref()?;
        latitudes.get(usize::try_from(y).ok()?).copied()
    }

    /// The shape of the grid the terrain covers.
    #[must_use]
    pub const fn grid(&self) -> Grid {
        self.grid
    }

    /// How many chunks wide the terrain is (east–west).
    #[must_use]
    pub const fn chunks_wide(&self) -> i32 {
        self.world_width_chunks
    }

    /// How many chunks tall the terrain is (north–south).
    #[must_use]
    pub const fn chunks_high(&self) -> i32 {
        self.grid.height() / CHUNK_SIZE
    }

    /// The identity of the chunk at `chunk`, wrapping `chunk.x` across the
    /// seam, or `None` beyond the north and south edges.
    #[must_use]
    pub fn chunk_stamp(&self, chunk: ChunkPos) -> Option<ChunkStamp> {
        if chunk.y < 0 || chunk.y >= self.chunks_high() {
            return None;
        }
        let x = chunk.x.rem_euclid(self.world_width_chunks);
        let index = to_index(chunk.y * self.world_width_chunks + x);
        Some(ChunkStamp(Arc::downgrade(&self.chunks[index])))
    }

    /// Changes the biome and base movement/vision properties of `tile`,
    /// wrapping across the seam. Copies only the chunk holding `tile` if
    /// shared. Returns `false` if `tile` lies beyond the north or south edge.
    pub fn set_biome(
        &mut self,
        tile: TilePos,
        biome: BiomeIndex,
        movement: Movement,
        vision_obstruction: VisionObstruction,
    ) -> bool {
        if self.grid.canonical(tile).is_none() {
            return false;
        }
        self.tile_mut(tile)
            .set_biome(biome, movement, vision_obstruction);
        true
    }

    /// The tile at `tile`, wrapping across the seam, or `None` beyond the
    /// north and south edges.
    #[must_use]
    pub fn tile(&self, tile: TilePos) -> Option<&Tile> {
        let (chunk, local) = self.locate(tile)?;
        Some(&self.chunks[chunk].tiles[local])
    }

    /// The chunk that holds `tile`, wrapping across the seam, or `None` beyond
    /// the north and south edges.
    #[must_use]
    pub fn chunk_containing(&self, tile: TilePos) -> Option<ChunkPos> {
        self.grid.canonical(tile).map(ChunkPos::of)
    }

    /// How `tile` affects movement, combining its biome and any prop on it.
    /// Tiles beyond the north and south edges count as impassable.
    #[must_use]
    pub fn movement(&self, tile: TilePos) -> Movement {
        self.tile(tile).map_or(Movement::IMPASSABLE, Tile::movement)
    }

    /// How much `tile` obstructs vision, combining its biome and any prop on
    /// it. Tiles beyond the north and south edges count as opaque.
    #[must_use]
    pub fn vision_obstruction(&self, tile: TilePos) -> VisionObstruction {
        self.tile(tile)
            .map_or(VisionObstruction::OPAQUE, Tile::vision_obstruction)
    }

    /// Whether movement onto `tile` is blocked, by an impassable prop or by an
    /// impassable biome. Tiles beyond the north and south edges count as
    /// blocked.
    #[must_use]
    pub fn is_blocked(&self, tile: TilePos) -> bool {
        self.movement(tile).is_impassable()
    }

    /// The tiles of the largest region of passable tiles, joined by their
    /// edges and across the seam, or `None` if every tile is blocked. On a
    /// tie, the region whose first tile comes first in row-major order.
    ///
    /// An entity placed there is never shut in a small pocket.
    #[must_use]
    pub fn largest_open_region(&self) -> Option<Vec<TilePos>> {
        let grid = self.grid;
        let regions = Regions::find(grid, |index| {
            (!self.is_blocked(grid.tile_at(index))).then_some(())
        });
        let largest = regions.largest()?;
        Some(
            regions
                .tiles(largest)
                .map(|index| grid.tile_at(index))
                .collect(),
        )
    }

    /// Places `prop` with its anchor at `anchor` and its `footprint` around
    /// it, across the seam and chunk boundaries if needed, combining its
    /// `movement` and `vision_obstruction` into every tile of the footprint.
    ///
    /// # Errors
    ///
    /// Returns an error, and changes nothing, if part of the footprint lies
    /// beyond the north or south edge, or on a tile that already holds a prop.
    /// An impassable biome tile can still hold a prop.
    pub fn place_prop(
        &mut self,
        anchor: TilePos,
        prop: PropIndex,
        footprint: &Footprint,
        movement: Movement,
        vision_obstruction: VisionObstruction,
    ) -> Result<(), PlacementError> {
        let anchor = self
            .grid
            .canonical(anchor)
            .ok_or(PlacementError::BeyondEdge)?;
        let mut cells = vec![(anchor, PropCell::Anchor(prop))];
        for &(offset, back) in footprint.others() {
            let tile = self
                .grid
                .translate(anchor, offset)
                .ok_or(PlacementError::BeyondEdge)?;
            cells.push((tile, PropCell::Part(back)));
        }
        for (index, &(tile, _)) in cells.iter().enumerate() {
            let repeated = cells[..index].iter().any(|&(earlier, _)| earlier == tile);
            let taken = self
                .tile(tile)
                .is_some_and(|tile| tile.prop() != PropCell::Empty);
            if repeated || taken {
                return Err(PlacementError::Occupied(tile));
            }
        }
        for (tile, cell) in cells {
            self.tile_mut(tile)
                .set_prop(cell, movement, vision_obstruction);
        }
        Ok(())
    }

    /// The tile at `tile`, for changing it. Copies its chunk first if anything
    /// else shares it.
    fn tile_mut(&mut self, tile: TilePos) -> &mut Tile {
        let (chunk, local) = self
            .locate(tile)
            .expect("only tiles between the edges are changed");
        let chunks = Arc::make_mut(&mut self.chunks);
        &mut Arc::make_mut(&mut chunks[chunk]).tiles[local]
    }

    /// The index of the chunk holding `tile` and of the tile inside it, or
    /// `None` beyond the north and south edges.
    fn locate(&self, tile: TilePos) -> Option<(usize, usize)> {
        let tile = self.grid.canonical(tile)?;
        let chunk = ChunkPos::of(tile);
        let origin = chunk.origin();
        let chunk_index = chunk.y * self.world_width_chunks + chunk.x;
        let local_index = (tile.y - origin.y) * CHUNK_SIZE + (tile.x - origin.x);
        Some((to_index(chunk_index), to_index(local_index)))
    }
}

fn to_index(value: i32) -> usize {
    usize::try_from(value).expect("canonical tiles give non-negative indices")
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use expanse_core::grid::TileOffset;

    use super::*;
    use crate::field::Fields;
    use crate::tile::BiomeIndex;

    /// A tile that records the position it was filled for.
    fn marked(tile: TilePos) -> Tile {
        Tile::new(
            Fields {
                elevation: u16::try_from(tile.x).expect("test worlds are small"),
                winter_temperature: u16::try_from(tile.y).expect("test worlds are small"),
                summer_temperature: 0,
                moisture: 0,
                vegetation: 0,
            },
            BiomeIndex(0),
            Movement::CLEAR,
            VisionObstruction::NONE,
        )
    }

    fn terrain(world_width_chunks: u16, world_height_chunks: u16) -> Terrain {
        Terrain::new(world_width_chunks, world_height_chunks, marked).expect("a terrain with tiles")
    }

    /// Catches tiles stored in one place and looked up in another, such as
    /// swapped rows and columns or a wrong count of chunks per row, and
    /// positions that are not wrapped first. The terrain is wider than high,
    /// so swapping the two shows.
    #[test]
    fn every_tile_maps_to_one_chunk_and_back_to_its_canonical_tile() {
        assert!(Terrain::new(0, 1, marked).is_none());
        assert!(Terrain::new(1, 0, marked).is_none());
        let terrain = terrain(3, 2);
        let grid = terrain.grid();
        assert_eq!(
            (grid.width(), grid.height()),
            (3 * CHUNK_SIZE, 2 * CHUNK_SIZE)
        );
        assert_eq!(Terrain::grid_for(3, 2), Some(grid));
        assert_eq!(Terrain::grid_for(0, 1), None);
        for x in (-2 * grid.width()..3 * grid.width()).step_by(3) {
            for y in -1..=grid.height() {
                let tile = TilePos::new(x, y);
                let Some(canonical) = grid.canonical(tile) else {
                    assert_eq!(terrain.tile(tile), None);
                    assert_eq!(terrain.chunk_containing(tile), None);
                    continue;
                };
                let origin = terrain
                    .chunk_containing(tile)
                    .expect("a tile between the edges")
                    .origin();
                let inside = (canonical.x - origin.x, canonical.y - origin.y);
                assert!(
                    (0..CHUNK_SIZE).contains(&inside.0) && (0..CHUNK_SIZE).contains(&inside.1),
                    "{tile:?} is not inside the chunk at {origin:?}"
                );
                assert_eq!(terrain.tile(tile), Some(&marked(canonical)), "{tile:?}");
            }
        }
    }

    /// Catches footprints that stop at the seam, or that are written on one
    /// side only.
    #[test]
    fn a_footprint_across_the_seam_applies_to_the_tiles_on_both_sides() {
        let mut terrain = terrain(2, 1);
        let east_edge = terrain.grid().width() - 1;
        let footprint = Footprint::new([
            TileOffset::new(1, 0),
            TileOffset::new(2, 0),
            TileOffset::new(0, 1),
        ])
        .expect("a valid footprint");
        let vision = VisionObstruction::from_percent(60).expect("valid");
        terrain
            .place_prop(
                TilePos::new(east_edge, 5),
                PropIndex(3),
                &footprint,
                Movement::IMPASSABLE,
                vision,
            )
            .expect("free tiles");
        for covered in [(east_edge, 5), (0, 5), (1, 5), (east_edge, 6), (-1, 5)] {
            let tile = TilePos::new(covered.0, covered.1);
            assert!(terrain.is_blocked(tile), "{tile:?}");
            assert_eq!(terrain.vision_obstruction(tile), vision, "{tile:?}");
        }
        for free in [(east_edge - 1, 5), (2, 5), (0, 6), (east_edge, 4)] {
            let tile = TilePos::new(free.0, free.1);
            assert!(!terrain.is_blocked(tile), "{tile:?}");
            assert_eq!(
                terrain.vision_obstruction(tile),
                VisionObstruction::NONE,
                "{tile:?}"
            );
        }
        let anchor_from_part = |tile| match terrain.tile(tile).map(Tile::prop) {
            Some(PropCell::Part(back)) => terrain.grid().translate(tile, back.into()),
            other => panic!("{tile:?} holds {other:?}"),
        };
        let anchor = Some(TilePos::new(east_edge, 5));
        assert_eq!(anchor_from_part(TilePos::new(1, 5)), anchor);
        assert_eq!(anchor_from_part(TilePos::new(east_edge, 6)), anchor);
    }

    /// Catches passable props wrongly treated as blocked, or prop movement and
    /// vision properties that fail to combine with the underlying biome.
    #[test]
    fn passable_and_slowing_props_combine_with_the_tile_biome() {
        let biome_move = Movement::from_penalty_percent(20).expect("valid");
        let biome_vision = VisionObstruction::from_percent(20).expect("valid");
        let mut terrain = Terrain::new(1, 1, |tile| {
            let mut base = marked(tile);
            base.set_biome(BiomeIndex(0), biome_move, biome_vision);
            base
        })
        .expect("a terrain with tiles");

        let flower = TilePos::new(2, 2);
        terrain
            .place_prop(
                flower,
                PropIndex(0),
                &Footprint::single_tile(),
                Movement::CLEAR,
                VisionObstruction::NONE,
            )
            .expect("free tile");
        assert!(!terrain.is_blocked(flower));
        assert_eq!(terrain.movement(flower), biome_move);
        assert_eq!(terrain.vision_obstruction(flower), biome_vision);

        let shrub = TilePos::new(4, 2);
        let shrub_move = Movement::from_penalty_percent(50).expect("valid");
        let shrub_vision = VisionObstruction::from_percent(50).expect("valid");
        terrain
            .place_prop(
                shrub,
                PropIndex(1),
                &Footprint::single_tile(),
                shrub_move,
                shrub_vision,
            )
            .expect("free tile");
        assert!(!terrain.is_blocked(shrub));
        assert_eq!(terrain.movement(shrub).penalty_percent(), Some(80));
        assert_eq!(terrain.vision_obstruction(shrub).percent(), 60);
    }

    /// Catches overlapping props, footprints cut off at an edge, and
    /// placements that fail halfway, leaving part of a footprint behind.
    #[test]
    fn a_placement_that_fails_changes_nothing() {
        let mut terrain = terrain(1, 1);
        let bottom = terrain.grid().height() - 1;
        let wide = Footprint::new([TileOffset::new(1, 0), TileOffset::new(2, 0)])
            .expect("a valid footprint");
        let rock = Footprint::single_tile();
        terrain
            .place_prop(
                TilePos::new(6, 4),
                PropIndex(0),
                &rock,
                Movement::IMPASSABLE,
                VisionObstruction::NONE,
            )
            .expect("a free tile");
        let before = terrain.clone();

        assert_eq!(
            terrain.place_prop(
                TilePos::new(4, 4),
                PropIndex(1),
                &wide,
                Movement::IMPASSABLE,
                VisionObstruction::NONE,
            ),
            Err(PlacementError::Occupied(TilePos::new(6, 4)))
        );
        let tall = Footprint::new([TileOffset::new(0, 1)]).expect("a valid footprint");
        assert_eq!(
            terrain.place_prop(
                TilePos::new(9, bottom),
                PropIndex(1),
                &tall,
                Movement::IMPASSABLE,
                VisionObstruction::NONE,
            ),
            Err(PlacementError::BeyondEdge)
        );
        let around_the_world =
            Footprint::new([TileOffset::new(CHUNK_SIZE, 0)]).expect("a valid footprint");
        assert_eq!(
            terrain.place_prop(
                TilePos::new(12, 4),
                PropIndex(1),
                &around_the_world,
                Movement::IMPASSABLE,
                VisionObstruction::NONE,
            ),
            Err(PlacementError::Occupied(TilePos::new(12, 4)))
        );
        assert_eq!(terrain, before);
    }

    /// Catches an impassable biome that does not block movement, or that
    /// keeps a prop off its tile, which would make placement depend on more
    /// than footprints.
    #[test]
    fn an_impassable_tile_is_blocked_and_can_still_hold_a_prop() {
        let water = TilePos::new(3, 3);
        let mut terrain = Terrain::new(1, 1, |tile| {
            let mut marked = marked(tile);
            if tile == water {
                marked.set_biome(BiomeIndex(0), Movement::IMPASSABLE, VisionObstruction::NONE);
            }
            marked
        })
        .expect("a terrain with tiles");
        assert!(terrain.is_blocked(water));
        assert!(!terrain.is_blocked(TilePos::new(3, 4)));
        terrain
            .place_prop(
                water,
                PropIndex(0),
                &Footprint::single_tile(),
                Movement::CLEAR,
                VisionObstruction::NONE,
            )
            .expect("an impassable tile without a prop is free");
        assert!(terrain.is_blocked(water));
    }

    /// Catches copies that grow with the terrain, and changes that reach a
    /// copy held elsewhere, such as a snapshot being drawn. Only the chunk
    /// that changed may be copied.
    #[test]
    fn a_change_copies_only_its_chunk_and_never_reaches_a_clone() {
        let mut terrain = terrain(2, 2);
        let snapshot = terrain.clone();
        assert!(Arc::ptr_eq(&terrain.chunks, &snapshot.chunks));

        let tile = TilePos::new(CHUNK_SIZE + 3, 4);
        terrain
            .place_prop(
                tile,
                PropIndex(0),
                &Footprint::single_tile(),
                Movement::IMPASSABLE,
                VisionObstruction::NONE,
            )
            .expect("a free tile");
        assert!(!snapshot.is_blocked(tile));
        assert!(terrain.is_blocked(tile));
        let shared: Vec<bool> = terrain
            .chunks
            .iter()
            .zip(snapshot.chunks.iter())
            .map(|(changed, kept)| Arc::ptr_eq(changed, kept))
            .collect();
        assert_eq!(shared, [true, false, true, true]);
    }

    /// Catches chunk stamps that fail to wrap east–west, return a stamp beyond
    /// the north or south edges, or stay equal after a chunk is edited.
    #[test]
    fn chunk_stamps_wrap_east_west_and_change_only_for_edited_chunks() {
        let mut terrain = terrain(2, 2);
        let before = terrain.chunk_stamp(ChunkPos { x: 1, y: 0 }).expect("valid");
        assert_eq!(
            terrain.chunk_stamp(ChunkPos { x: -1, y: 0 }),
            Some(before.clone())
        );
        assert_eq!(
            terrain.chunk_stamp(ChunkPos { x: 3, y: 0 }),
            Some(before.clone())
        );
        assert_eq!(terrain.chunk_stamp(ChunkPos { x: 0, y: -1 }), None);
        assert_eq!(terrain.chunk_stamp(ChunkPos { x: 0, y: 2 }), None);

        let untouched = terrain.chunk_stamp(ChunkPos { x: 0, y: 1 }).expect("valid");
        assert!(terrain.set_biome(
            TilePos::new(CHUNK_SIZE + 1, 2),
            BiomeIndex(2),
            Movement::IMPASSABLE,
            VisionObstruction::NONE,
        ));
        assert!(!terrain.set_biome(
            TilePos::new(0, -1),
            BiomeIndex(2),
            Movement::IMPASSABLE,
            VisionObstruction::NONE,
        ));

        assert_ne!(terrain.chunk_stamp(ChunkPos { x: 1, y: 0 }), Some(before));
        assert_eq!(
            terrain.chunk_stamp(ChunkPos { x: 0, y: 1 }),
            Some(untouched)
        );
    }
}
