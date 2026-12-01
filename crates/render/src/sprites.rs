//! Gathers, culls, sorts, and batches prop and entity sprites for a frame.
//!
//! Props are drawn once, at their anchor tile. Ground-layer props are drawn
//! first so actors approaching from any direction render on top of them;
//! standing props and entities sort by anchor row (`y`), sprite height (so
//! shorter props draw beneath taller overhanging canopies on either side of
//! the same row), column (`x`), and a stable key. Culling expands the visible
//! tile range by the container's largest overhang so sprites anchored outside
//! the view whose image reaches into it are still drawn.

use std::iter;

use bytemuck::{Pod, Zeroable};
use expanse_assets::{Overhang, SpriteIndex, TILE_SIZE};
use expanse_core::grid::TilePos;
use expanse_core::time::Season;
use expanse_terrain::{PropCell, PropIndex, SpriteLayer};

use crate::assets::Assets;
use crate::camera::{Camera, Viewport, VisibleTileRange};
use crate::interpolation::Interpolation;

/// One textured sprite instance in world-tile coordinates.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct SpriteInstance {
    /// Top-left corner of the sprite in world-tile coordinates.
    pub origin: [f32; 2],
    /// Width and height of the sprite in world tiles.
    pub size: [f32; 2],
    /// Top-left texel (inside padding) on its atlas page.
    pub texel_origin: [f32; 2],
    /// Width and height in texels on its atlas page.
    pub texel_size: [f32; 2],
}

/// A contiguous run of sorted [`SpriteInstance`]s that sample one atlas page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpriteBatch {
    pub atlas: u16,
    pub start: u32,
    pub count: u32,
}

/// Stable tie-breaker when two sprites share the exact same layer and anchor
/// `(x, y)`. Props precede entities, and entities order by their ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SpriteKey {
    Prop(PropIndex),
    Entity(u32),
}

#[derive(Debug, Clone, Copy)]
struct SortableSprite {
    layer: SpriteLayer,
    y: f32,
    height_px: u32,
    x: f32,
    key: SpriteKey,
    sprite: SpriteIndex,
    variant: Season,
}

/// Reusable per-frame sprite draw list: sorted instances and their atlas runs.
#[derive(Debug, Default)]
pub(crate) struct SpriteScene {
    entries: Vec<SortableSprite>,
    pub instances: Vec<SpriteInstance>,
    pub batches: Vec<SpriteBatch>,
}

impl SpriteScene {
    /// Rebuilds the visible sprites for the current frame, reusing allocations.
    ///
    /// When `include_props` is `true`, prop sprites anchored in the
    /// overhang-expanded view are gathered alongside entities; otherwise only
    /// entities are emitted (for flat biome/field debug views).
    pub(crate) fn build(
        &mut self,
        camera: &Camera,
        viewport: Viewport,
        interpolation: &Interpolation<'_>,
        assets: &Assets,
        include_props: bool,
    ) {
        self.entries.clear();
        self.instances.clear();
        self.batches.clear();

        let Some(visible) = camera.visible_tiles(viewport) else {
            return;
        };

        let terrain = &interpolation.current.terrain;
        let calendar_season = interpolation.current.date.season();
        let container = assets.container();
        let range = expanded_range(
            visible,
            container.largest_overhang(),
            terrain.grid().height(),
        );

        if include_props {
            self.gather_props(terrain, range, calendar_season, assets, container);
        }

        #[expect(
            clippy::cast_precision_loss,
            reason = "world widths and visible tile coordinates fit within f32"
        )]
        let (width, min_y, end_y) = (
            terrain.grid().width() as f32,
            range.min_y as f32,
            (range.max_y + 1) as f32,
        );
        let wanderer = assets.wanderer_sprite();
        let wanderer_height = container.sprite(wanderer).size()[1];
        for (id, position) in interpolation.entity_positions() {
            if position.y + 1.0 <= min_y || position.y >= end_y {
                continue;
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "visible entity tile coordinates fit within i32"
            )]
            let anchor = TilePos::new(position.x.floor() as i32, position.y.floor() as i32);
            let variant = assets
                .tile_season_mode(terrain, anchor)
                .variant(calendar_season);
            for x in repeats(position.x, width, range) {
                self.entries.push(SortableSprite {
                    layer: SpriteLayer::Standing,
                    y: position.y,
                    height_px: wanderer_height,
                    x,
                    key: SpriteKey::Entity(id.0),
                    sprite: wanderer,
                    variant,
                });
            }
        }

        self.entries.sort_unstable_by(|a, b| {
            a.layer
                .cmp(&b.layer)
                .then_with(|| a.y.total_cmp(&b.y))
                .then_with(|| a.height_px.cmp(&b.height_px))
                .then_with(|| a.x.total_cmp(&b.x))
                .then_with(|| a.key.cmp(&b.key))
        });

        self.emit_batches(container);
    }

    fn gather_props(
        &mut self,
        terrain: &expanse_terrain::Terrain,
        range: VisibleTileRange,
        calendar_season: Season,
        assets: &Assets,
        container: &expanse_assets::Container,
    ) {
        for y in range.min_y..=range.max_y {
            for x in range.min_x..=range.max_x {
                let pos = TilePos::new(x, y);
                let Some(tile) = terrain.tile(pos) else {
                    continue;
                };
                let PropCell::Anchor(kind) = tile.prop() else {
                    continue;
                };
                let resolved = assets.prop_sprite(kind);
                let height_px = container.sprite(resolved.sprite).size()[1];
                let variant = assets
                    .tile_season_mode(terrain, pos)
                    .variant(calendar_season);
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "visible tile coordinates fit within f32"
                )]
                let (ax, ay) = (x as f32, y as f32);
                self.entries.push(SortableSprite {
                    layer: resolved.layer,
                    y: ay,
                    height_px,
                    x: ax,
                    key: SpriteKey::Prop(kind),
                    sprite: resolved.sprite,
                    variant,
                });
            }
        }
    }

    fn emit_batches(&mut self, container: &expanse_assets::Container) {
        #[expect(clippy::cast_precision_loss, reason = "TILE_SIZE is 16, exact in f32")]
        let tile = TILE_SIZE as f32;
        for entry in &self.entries {
            let sprite = container.sprite(entry.sprite);
            let variants = sprite.variants();
            let region = if variants.len() == 1 {
                variants[0][0]
            } else {
                variants[entry.variant.index()][0]
            };
            let [width_px, height_px] = sprite.size();
            let [anchor_x, anchor_y] = sprite.anchor();
            #[expect(
                clippy::cast_precision_loss,
                reason = "atlas coordinates and sprite dimensions are at most 2048 px, exact in f32"
            )]
            let instance = SpriteInstance {
                origin: [
                    entry.x - anchor_x as f32 / tile,
                    entry.y - anchor_y as f32 / tile,
                ],
                size: [width_px as f32 / tile, height_px as f32 / tile],
                texel_origin: [region.x as f32, region.y as f32],
                texel_size: [width_px as f32, height_px as f32],
            };
            let start =
                u32::try_from(self.instances.len()).expect("sprite instance count fits in u32");
            self.instances.push(instance);
            if let Some(last) = self.batches.last_mut()
                && last.atlas == region.atlas
            {
                last.count += 1;
            } else {
                self.batches.push(SpriteBatch {
                    atlas: region.atlas,
                    start,
                    count: 1,
                });
            }
        }
    }
}

fn overhang_tiles(pixels: u32) -> i32 {
    i32::try_from(pixels.div_ceil(TILE_SIZE)).expect("sprite overhang in tiles fits in i32")
}

/// Expands `visible` on every side by the opposite `overhang`, so any sprite
/// anchored outside `visible` whose image reaches into it lies inside the
/// returned range. Rows stay within `0..height`.
fn expanded_range(visible: VisibleTileRange, overhang: Overhang, height: i32) -> VisibleTileRange {
    VisibleTileRange {
        min_x: visible.min_x.saturating_sub(overhang_tiles(overhang.right)),
        max_x: visible.max_x.saturating_add(overhang_tiles(overhang.left)),
        min_y: visible
            .min_y
            .saturating_sub(overhang_tiles(overhang.down))
            .max(0),
        max_y: visible
            .max_y
            .saturating_add(overhang_tiles(overhang.up))
            .min(height - 1),
    }
}

/// The unwrapped columns at which something one tile wide at canonical `x`, in
/// a world `width` tiles wide, overlaps `range`.
fn repeats(x: f32, width: f32, range: VisibleTileRange) -> impl Iterator<Item = f32> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "visible tile coordinates fit within f32"
    )]
    let (min_x, end_x) = (range.min_x as f32, (range.max_x + 1) as f32);
    let mut first = x + width * ((min_x - 1.0 - x) / width).ceil();
    if first + 1.0 <= min_x {
        first += width;
    }
    iter::successors(Some(first), move |&column| Some(column + width))
        .take_while(move |&column| column < end_x)
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use expanse_assets::{Container, GroundEntry, PADDING, Region, SpriteEntry};
    use expanse_core::asset::{GroundId, SpriteId};
    use expanse_core::grid::TileOffset;
    use expanse_core::time::{Calendar, Tick};
    use expanse_sim::{EntityId, EntityView, Motion, Snapshot};
    use expanse_terrain::{
        BiomeDefinition, BiomeIndex, BiomeTable, CHUNK_SIZE, FieldRanges, Fields, Footprint,
        Latitude, Movement, MovementDefinition, PropKindDefinition, Terrain, Tile,
        VisionObstruction, temperature_from_celsius,
    };

    use crate::assets::{AssetContent, SeasonalStyle};
    use crate::camera::{CameraConfig, WorldPoint};

    use super::*;

    /// Where the `tall` standing prop sprite sits on its atlas page. It is 4×5
    /// tiles, anchored 1 tile right of and 3 tiles below its top-left corner,
    /// so it overhangs its anchor tile by 1 tile left, 2 right, 3 up and 1
    /// down.
    const TALL: Region = Region {
        atlas: 0,
        x: 10,
        y: 20,
    };

    /// Where the 1×1 `flat` ground-layer prop sprite sits.
    const FLAT: Region = Region {
        atlas: 0,
        x: 200,
        y: 20,
    };

    /// Where the 1×1 `short` standing prop sprite sits (e.g. a shrub).
    const SHORT: Region = Region {
        atlas: 0,
        x: 240,
        y: 20,
    };

    /// Where the 1×1 `walker` entity sprite sits, on the atlas page passed to
    /// [`build_assets`].
    const WALKER_X: u32 = 100;

    fn ground_id(name: &str) -> GroundId {
        GroundId::new(name).expect("valid ground name")
    }

    fn sprite_id(name: &str) -> SpriteId {
        SpriteId::new(name).expect("valid sprite name")
    }

    /// Builds a biome table with three prop kinds: `tall` (index 0, standing,
    /// covering `footprint` beside its anchor), `flat` (index 1, ground layer,
    /// single tile), and `short` (index 2, standing, single tile), and resolved
    /// assets whose `walker` entity sprite is on atlas page `walker_atlas`.
    fn build_assets(footprint: &[(i32, i32)], walker_atlas: u16) -> (BiomeTable, Assets) {
        let ground_region = Region {
            atlas: 0,
            x: PADDING,
            y: PADDING,
        };
        let walker = Region {
            atlas: walker_atlas,
            x: WALKER_X,
            y: TALL.y,
        };
        let container = Container::new(
            Vec::new(),
            vec![GroundEntry::new(
                ground_id("grass"),
                vec![vec![ground_region]],
            )],
            Vec::new(),
            vec![
                SpriteEntry::new(sprite_id("tall"), [64, 80], [16, 48], vec![vec![TALL]]),
                SpriteEntry::new(
                    sprite_id("flat"),
                    [TILE_SIZE, TILE_SIZE],
                    [0, 0],
                    vec![vec![FLAT]],
                ),
                SpriteEntry::new(
                    sprite_id("short"),
                    [TILE_SIZE, TILE_SIZE],
                    [0, 0],
                    vec![vec![SHORT]],
                ),
                SpriteEntry::new(
                    sprite_id("walker"),
                    [TILE_SIZE, TILE_SIZE],
                    [0, 0],
                    vec![vec![walker]],
                ),
            ],
        );
        let table = BiomeTable::new(
            vec![BiomeDefinition {
                name: "plain".to_owned(),
                ranges: FieldRanges::default(),
                map_colour: [0, 0, 0],
                ground: ground_id("grass"),
                movement: MovementDefinition::CLEAR,
                vision_obstruction: 0.0,
                props: Vec::new(),
            }],
            vec![
                PropKindDefinition {
                    name: "tall".to_owned(),
                    footprint: footprint
                        .iter()
                        .map(|&(dx, dy)| TileOffset::new(dx, dy))
                        .collect(),
                    movement: MovementDefinition::Impassable,
                    vision_obstruction: 1.0,
                    sprite: sprite_id("tall"),
                    layer: SpriteLayer::Standing,
                },
                PropKindDefinition {
                    name: "flat".to_owned(),
                    footprint: Vec::new(),
                    movement: MovementDefinition::CLEAR,
                    vision_obstruction: 0.0,
                    sprite: sprite_id("flat"),
                    layer: SpriteLayer::Ground,
                },
                PropKindDefinition {
                    name: "short".to_owned(),
                    footprint: Vec::new(),
                    movement: MovementDefinition::Passable(0.5),
                    vision_obstruction: 0.4,
                    sprite: sprite_id("short"),
                    layer: SpriteLayer::Standing,
                },
            ],
        )
        .expect("valid table");
        let content = AssetContent {
            drawing_order: vec![ground_id("grass")],
            wanderer_sprite: sprite_id("walker"),
            seasonal: SeasonalStyle {
                evergreen_swing_threshold_celsius: 10.0,
                fixed_variant: Season::Summer,
            },
        };
        let assets = Assets::resolve(container, &table, &content).expect("assets resolve");
        (table, assets)
    }

    /// A world one chunk (32×32 tiles) in size, without props.
    fn empty_terrain() -> Terrain {
        let fields = Fields {
            elevation: 0,
            winter_temperature: 0,
            summer_temperature: 0,
            moisture: 0,
            vegetation: 0,
        };
        Terrain::new(1, 1, |_| {
            Tile::new(
                fields,
                BiomeIndex(0),
                Movement::CLEAR,
                VisionObstruction::NONE,
            )
        })
        .expect("valid terrain")
    }

    /// Places a single-tile `tall` prop at each of `anchors`.
    fn place(terrain: &mut Terrain, anchors: &[(i32, i32)]) {
        for &(x, y) in anchors {
            terrain
                .place_prop(
                    TilePos::new(x, y),
                    PropIndex(0),
                    &Footprint::single_tile(),
                    Movement::IMPASSABLE,
                    VisionObstruction::OPAQUE,
                )
                .expect("free tile");
        }
    }

    /// A snapshot of `terrain` with an entity standing still on each of
    /// `entities`.
    fn snapshot(terrain: &Terrain, entities: &[(i32, i32)]) -> Snapshot {
        snapshot_in(terrain, entities, Season::Spring)
    }

    fn snapshot_in(terrain: &Terrain, entities: &[(i32, i32)], season: Season) -> Snapshot {
        let calendar = Calendar::new(10, 1, season).expect("valid calendar");
        let entities = (0..)
            .zip(entities)
            .map(|(id, &(x, y))| {
                let tile = TilePos::new(x, y);
                EntityView {
                    id: EntityId(id),
                    motion: Motion {
                        from: tile,
                        to: tile,
                        start: Tick::ZERO,
                        end: Tick::new(2),
                    },
                }
            })
            .collect();
        Snapshot {
            tick: Tick::ZERO,
            date: calendar.date(Tick::ZERO),
            terrain: terrain.clone(),
            entities,
        }
    }

    fn still(snapshot: &Snapshot) -> Interpolation<'_> {
        Interpolation {
            previous: snapshot,
            current: snapshot,
            progress: 0.0,
        }
    }

    /// A camera at 10 pixels per tile centred on `(x, y)`.
    fn camera(terrain: &Terrain, x: f32, y: f32) -> Camera {
        let config = CameraConfig {
            initial_pixels_per_tile: 10.0,
            min_pixels_per_tile: 5.0,
            max_pixels_per_tile: 40.0,
            art_pixels_per_tile: 10,
        };
        Camera::new(config, terrain.grid(), WorldPoint::new(x, y)).expect("valid camera")
    }

    /// The sprites drawn for `snapshot` through a camera centred on `(x, y)`
    /// with a `size`×`size` pixel viewport, props included.
    fn draw(assets: &Assets, snapshot: &Snapshot, (x, y): (f32, f32), size: f32) -> SpriteScene {
        let mut scene = SpriteScene::default();
        scene.build(
            &camera(&snapshot.terrain, x, y),
            Viewport::new(size, size),
            &still(snapshot),
            assets,
            true,
        );
        scene
    }

    /// A drawn instance, as its sprite and the tile it is anchored at.
    #[derive(Debug, PartialEq)]
    enum Drawn {
        Tall([f32; 2]),
        Flat([f32; 2]),
        Short([f32; 2]),
        Walker([f32; 2]),
    }

    /// The instances of `scene` in draw order.
    #[expect(
        clippy::cast_precision_loss,
        clippy::float_cmp,
        reason = "texel coordinates are small integers, exact in f32"
    )]
    fn drawn(scene: &SpriteScene) -> Vec<Drawn> {
        let tall = [TALL.x as f32, TALL.y as f32];
        let flat = [FLAT.x as f32, FLAT.y as f32];
        let short = [SHORT.x as f32, SHORT.y as f32];
        scene
            .instances
            .iter()
            .map(|instance| {
                let [x, y] = instance.origin;
                if instance.texel_origin == tall {
                    Drawn::Tall([x + 1.0, y + 3.0])
                } else if instance.texel_origin == flat {
                    Drawn::Flat([x, y])
                } else if instance.texel_origin == short {
                    Drawn::Short([x, y])
                } else {
                    Drawn::Walker([x, y])
                }
            })
            .collect()
    }

    /// Catches culling that drops a sprite anchored outside the view whose
    /// image reaches into it, uses the wrong side's overhang, stops at the
    /// east–west seam, or keeps sprites anchored beyond the largest overhang.
    #[test]
    fn a_sprite_anchored_outside_the_view_but_reaching_into_it_is_drawn() {
        let (_, assets) = build_assets(&[], 0);
        // A 60×60 viewport centred on (3, 15) shows tiles x in 0..=5 and
        // y in 12..=17. With the `tall` overhangs, anchors at x in -2..=6 and
        // y in 11..=20 reach into it; x = -2 is canonical column 30.
        let reaching = [(30, 15), (6, 15), (3, 11), (3, 20)];
        let beyond = [(29, 15), (7, 15), (3, 10), (3, 21)];
        let mut terrain = empty_terrain();
        place(&mut terrain, &reaching);
        place(&mut terrain, &beyond);
        // Walkers have no overhang but are culled to the same range.
        let all: Vec<_> = reaching.into_iter().chain(beyond).collect();

        let scene = draw(&assets, &snapshot(&terrain, &all), (3.0, 15.0), 60.0);

        assert_eq!(
            drawn(&scene),
            [
                Drawn::Walker([3.0, 11.0]),
                Drawn::Tall([3.0, 11.0]),
                Drawn::Walker([-2.0, 15.0]),
                Drawn::Walker([6.0, 15.0]),
                Drawn::Tall([-2.0, 15.0]),
                Drawn::Tall([6.0, 15.0]),
                Drawn::Walker([3.0, 20.0]),
                Drawn::Tall([3.0, 20.0]),
            ]
        );
    }

    /// Catches sorting by the top of the image instead of the anchor, sorting
    /// by `x` before `y` or before height (which would draw a shrub east of a
    /// tree trunk on top of the canopy), drawing an entity before a same-height
    /// prop on its tile, or sorting a ground-layer prop after an entity north
    /// of it.
    #[test]
    fn ground_props_draw_before_standing_sprites_sorted_by_row_and_height() {
        let (_, assets) = build_assets(&[], 0);
        let mut terrain = empty_terrain();
        place(&mut terrain, &[(10, 10)]);
        // A ground-layer prop south of every walker still draws first.
        terrain
            .place_prop(
                TilePos::new(10, 12),
                PropIndex(1),
                &Footprint::single_tile(),
                Movement::CLEAR,
                VisionObstruction::NONE,
            )
            .expect("free tile");
        // A short standing prop immediately east of the tall prop on the same
        // row must still draw before the tall canopy, and before a same-height
        // walker sharing its tile.
        terrain
            .place_prop(
                TilePos::new(11, 10),
                PropIndex(2),
                &Footprint::single_tile(),
                Movement::from_penalty_percent(50).expect("valid"),
                VisionObstruction::from_percent(40).expect("valid"),
            )
            .expect("free tile");
        let walkers = [(10, 11), (11, 10), (10, 9), (9, 10)];

        let scene = draw(&assets, &snapshot(&terrain, &walkers), (10.0, 10.0), 120.0);

        assert_eq!(
            drawn(&scene),
            [
                Drawn::Flat([10.0, 12.0]),
                Drawn::Walker([10.0, 9.0]),
                Drawn::Walker([9.0, 10.0]),
                Drawn::Short([11.0, 10.0]),
                Drawn::Walker([11.0, 10.0]),
                Drawn::Tall([10.0, 10.0]),
                Drawn::Walker([10.0, 11.0]),
            ]
        );
    }

    /// Catches a multi-tile prop drawn once per footprint tile instead of once
    /// at its anchor, a wrong size or atlas region, and a reused scene that
    /// keeps sprites from its previous build.
    #[test]
    fn a_multi_tile_prop_is_drawn_once_at_its_anchor() {
        let (table, assets) = build_assets(&[(0, -1), (1, -1), (1, 0)], 0);
        let mut terrain = empty_terrain();
        let kind = table.prop_kind(PropIndex(0));
        terrain
            .place_prop(
                TilePos::new(10, 10),
                PropIndex(0),
                kind.footprint(),
                kind.movement(),
                kind.vision_obstruction(),
            )
            .expect("free tiles");
        let snapshot = snapshot(&terrain, &[]);

        let mut scene = draw(&assets, &snapshot, (10.0, 10.0), 100.0);

        assert_eq!(
            scene.instances,
            [SpriteInstance {
                origin: [9.0, 7.0],
                size: [4.0, 5.0],
                texel_origin: [10.0, 20.0],
                texel_size: [64.0, 80.0],
            }]
        );

        // Debug views leave props out.
        scene.build(
            &camera(&terrain, 10.0, 10.0),
            Viewport::new(100.0, 100.0),
            &still(&snapshot),
            &assets,
            false,
        );
        assert_eq!(scene.instances, []);
        assert_eq!(scene.batches, []);
    }

    /// Catches batching that reorders sprites across atlas pages (breaking
    /// painter's order) or fails to coalesce adjacent sprites on the same page.
    #[test]
    fn batches_preserve_sorted_order_across_atlas_pages() {
        let (_, assets) = build_assets(&[], 1);
        let mut terrain = empty_terrain();
        // In draw order: two props on page 0, a walker on page 1, then one
        // more prop on page 0.
        place(&mut terrain, &[(10, 8), (10, 9), (10, 11)]);

        let scene = draw(
            &assets,
            &snapshot(&terrain, &[(10, 10)]),
            (10.0, 10.0),
            100.0,
        );

        assert_eq!(
            scene.batches,
            [
                SpriteBatch {
                    atlas: 0,
                    start: 0,
                    count: 2,
                },
                SpriteBatch {
                    atlas: 1,
                    start: 2,
                    count: 1,
                },
                SpriteBatch {
                    atlas: 0,
                    start: 3,
                    count: 1,
                },
            ]
        );
    }

    /// Catches seam repeats that are missing, duplicated or shifted, and edge
    /// checks that drop a sprite partly inside the range or keep one that only
    /// touches it.
    #[test]
    fn repeats_are_the_columns_where_a_sprite_overlaps_the_range() {
        let range = |min_x, max_x| VisibleTileRange {
            min_x,
            max_x,
            min_y: 0,
            max_y: 0,
        };
        let cases = [
            // A range wider than the world, around the seam.
            (31.25, range(-34, 33), vec![-32.75, -0.75, 31.25]),
            // The repeat at -1.0 only touches column 0.
            (31.0, range(0, 35), vec![31.0]),
            // Half inside the west edge, then touching it.
            (9.5, range(10, 15), vec![9.5]),
            (9.0, range(10, 15), vec![]),
            // Half inside the east edge, then touching it.
            (15.5, range(10, 15), vec![15.5]),
            (16.0, range(10, 15), vec![]),
        ];
        for (x, range, expected) in cases {
            // `take` turns a mistake that never ends the sequence into a failure.
            let columns: Vec<f32> = repeats(x, 32.0, range).take(4).collect();
            assert_eq!(columns, expected, "x = {x}, {range:?}");
        }
    }

    fn seasonal_test_assets() -> (Assets, Vec<Vec<Region>>, Region) {
        let ground_region = Region {
            atlas: 0,
            x: PADDING,
            y: PADDING,
        };
        let tree_variants: Vec<Vec<Region>> = Season::ALL
            .iter()
            .enumerate()
            .map(|(i, _)| {
                vec![Region {
                    atlas: 0,
                    x: 100 + u32::try_from(i).expect("small") * 20,
                    y: 40,
                }]
            })
            .collect();
        let rock_region = Region {
            atlas: 0,
            x: 200,
            y: 40,
        };
        let container = Container::new(
            Vec::new(),
            vec![GroundEntry::new(
                ground_id("grass"),
                vec![vec![ground_region]],
            )],
            Vec::new(),
            vec![
                SpriteEntry::new(
                    sprite_id("tree"),
                    [TILE_SIZE, TILE_SIZE],
                    [0, 0],
                    tree_variants.clone(),
                ),
                SpriteEntry::new(
                    sprite_id("rock"),
                    [TILE_SIZE, TILE_SIZE],
                    [0, 0],
                    vec![vec![rock_region]],
                ),
                SpriteEntry::new(
                    sprite_id("walker"),
                    [TILE_SIZE, TILE_SIZE],
                    [0, 0],
                    vec![vec![ground_region]],
                ),
            ],
        );
        let table = BiomeTable::new(
            vec![BiomeDefinition {
                name: "plain".to_owned(),
                ranges: FieldRanges::default(),
                map_colour: [0, 0, 0],
                ground: ground_id("grass"),
                movement: MovementDefinition::CLEAR,
                vision_obstruction: 0.0,
                props: Vec::new(),
            }],
            vec![
                PropKindDefinition {
                    name: "tree".to_owned(),
                    footprint: Vec::new(),
                    movement: MovementDefinition::Impassable,
                    vision_obstruction: 1.0,
                    sprite: sprite_id("tree"),
                    layer: SpriteLayer::Standing,
                },
                PropKindDefinition {
                    name: "rock".to_owned(),
                    footprint: Vec::new(),
                    movement: MovementDefinition::Impassable,
                    vision_obstruction: 0.0,
                    sprite: sprite_id("rock"),
                    layer: SpriteLayer::Standing,
                },
            ],
        )
        .expect("valid table");
        let content = AssetContent {
            drawing_order: vec![ground_id("grass")],
            wanderer_sprite: sprite_id("walker"),
            seasonal: SeasonalStyle {
                evergreen_swing_threshold_celsius: 10.0,
                fixed_variant: Season::Summer,
            },
        };
        let assets = Assets::resolve(container, &table, &content).expect("valid assets");
        (assets, tree_variants, rock_region)
    }

    /// Catches sprites that ignore seasonal variants, invert the wrong
    /// hemisphere, or vary on low-swing evergreen tiles; and verifies
    /// single-variant sprites never change across seasons.
    #[test]
    fn seasonal_sprites_follow_hemisphere_and_evergreen_threshold() {
        let (assets, tree_variants, rock_region) = seasonal_test_assets();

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
        latitudes[1] = Latitude::from_degrees(-30.0).expect("valid");
        latitudes[2] = Latitude::from_degrees(-5.0).expect("valid");
        let mut terrain = Terrain::new(1, 1, |pos| {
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

        // Row 0 (north), row 1 (south), row 2 (south but low swing -> fixed Summer),
        // and row 3 (north, single-variant rock).
        for (y, prop_index) in [(0, 0), (1, 0), (2, 0), (3, 1)] {
            terrain
                .place_prop(
                    TilePos::new(10, y),
                    PropIndex(prop_index),
                    &Footprint::single_tile(),
                    Movement::IMPASSABLE,
                    VisionObstruction::NONE,
                )
                .expect("free tile");
        }

        // In calendar Spring:
        // - row 0 (north) -> Spring (index 0)
        // - row 1 (south) -> Autumn (index 2)
        // - row 2 (evergreen) -> Summer (index 1)
        // - row 3 (single-variant rock) -> its only variant
        let scene = draw(
            &assets,
            &snapshot_in(&terrain, &[], Season::Spring),
            (10.0, 2.0),
            200.0,
        );
        #[expect(
            clippy::cast_precision_loss,
            reason = "small integer coordinates fit in f32"
        )]
        let expected: Vec<[f32; 2]> = [
            tree_variants[Season::Spring.index()][0],
            tree_variants[Season::Autumn.index()][0],
            tree_variants[Season::Summer.index()][0],
            rock_region,
        ]
        .into_iter()
        .map(|r| [r.x as f32, r.y as f32])
        .collect();
        let actual: Vec<[f32; 2]> = scene.instances.iter().map(|i| i.texel_origin).collect();
        assert_eq!(actual, expected);
    }
}
