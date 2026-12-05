# Proposal: visual variety

How the world could show many looks of each tree, ground and patch of clutter
without making the simulation carry them. Under discussion. It does not change
the biome table's content or the rules of generation in
[the M1 spec](../specs/M1.md), except where it says so.

## Problem

The terrain can hold many prop kinds, grouped by variation noise, with seasonal
variants and animation frames. Four limits make the drawn world repetitive:

- **One image per prop kind.** A prop kind names one sprite, and a sprite's
  variants are only its seasons and frames
  ([`container.rs`](../../crates/assets/src/container.rs)). Five shapes of one
  tree need five prop kinds: five names in saves, five densities to tune in
  every biome, five copies of movement and vision obstruction.
- **One full tile per ground.** Every tile inside a wide area of one ground
  shows the same image, so the grid shows.
- **Clutter takes the prop slot.** A tile holds at most one prop. Flat clutter
  is a prop, so it competes with trees and rocks for tiles, is stored in the
  terrain, and carries movement and vision obstruction it does not need.
- **Placement sees only the biome.** A prop kind's density depends on the
  tile's biome and its own noise. It cannot follow a field, a shore or a biome
  edge, or another kind's groves.

## Goals

- Many looks of one prop kind or ground, chosen without the simulation.
- Dense flat clutter that never blocks a prop.
- Every look and every piece of clutter is the same each time the same tile is
  drawn, in every season and after every restart.
- No per-tile variety stored in the terrain, and no change to what a save will
  store, for the first three parts.
- The game keeps working with the placeholders alone, and the placeholders
  exercise every new path.

Not a goal: tinting or scaling sprites, which would break the pack's palette
and pixel grid.

## Proposal

Four parts, in order of value for effort. Parts 1 to 3 are presentation only;
part 4 changes generation.

A new term, **look**: one of several images that an asset ID may show at a
place, chosen by presentation. A look has its own seasonal variants and frames.
"Variant" keeps its meaning (a season's image) and "variation" keeps its
meaning (noise on a prop kind's density).

### 1. Looks of a sprite

- **Asset side.** A sprite entry in the container holds looks, each with its
  own rectangle, anchor, positive integer weight (default `1`), seasonal
  variants (`1` or `4`), and frames. Positive integer weights preserve `Eq` on
  `Container` and let rare shapes, such as a dead tree among living ones, stay
  rare. Per-look variant counts let a constant look sit beside seasonal ones
  without duplicating four identical regions. The recipe, and later the region
  mapping of item 7, lists the looks of an ID; content still names one sprite
  ID per prop kind.
- **Choice.** For a prop, the renderer hashes its canonical anchor tile (so
  wrapped copies across the east–west seam agree) and the stable `SpriteId`
  (not its container index), then selects a look by weighted draw. The look
  does not depend on the season, so a tree keeps its shape all year. Moving
  entities do not hash their tile position, which would make them flicker as
  they walk; they use look `0` (or their `EntityId` / later appearance).
- **Footprint and sorting.** All looks of a sprite share the prop kind's
  footprint. Their images may differ in size; `Container::largest_overhang`
  folds the overhang across every look. The sprite gatherer selects each prop's
  look before sorting so `height_px` comes from the chosen look.
- **Placeholders.** The placeholder recipes give some sprites two or three
  looks with differing shapes or weights, so tests and the game exercise
  weighted selection and overhang calculation without the pack.

### 2. Interior looks of a ground

- **Asset side.** A ground's block may come with extra `16×16` interior looks,
  packed on the same atlas page with matching variant and frame structure. The
  other 46 shapes keep one image each, and `GroundPairEntry` stays unchanged.
- **Where they apply.** Interior looks apply only on single-layer tiles
  (`layers.len() == 1`, where all eight neighbours are at the tile's ground
  rank or above). Transition tiles—including their `mask = 255` base layer
  peeking beneath a higher ground—keep the plain full tile so details are not
  clipped by an upper edge.
- **GPU representation.** Each extra interior look is appended to
  `ground_blocks` as its own `BlockId` and emitted with `slot (0, 0)`. Because
  [`terrain.wgsl`](../../crates/render/src/terrain.wgsl) adds
  `slot * CELL_SIZE` to `blocks[block_index].variants[variant]`, interior looks
  need no shader change, no extra GPU buffer, and none of the free bits in
  `block_and_flags`.
- **Choice and weights.** The terrain mesh hashes the canonical tile position
  and the stable `GroundId`, then selects by positive integer weight. The blob
  block's built-in full tile carries a weight alongside the extra looks, so a
  plain tile can stay common without duplicating its pixels. The cached chunk
  is built once, so the choice costs nothing per frame.
- [ART.md](../ART.md) already asks for three or four interior variations per
  ground; this part gives them a place.

### 3. Decoration

A new term, **decoration**: flat clutter drawn by presentation only. It is not
in the terrain, has no movement or vision obstruction, and actors never
perceive it.

- **Content.** Each biome lists its decoration kinds: a sprite ID, a density,
  and an optional variation, as for props. The game binary passes the list to
  presentation with the seasonal style; `Assets::resolve` already receives
  `&BiomeTable` (for `biome_grounds`), so resolving decorations per biome adds
  no new coupling. The engine still names no decoration.
- **Placement.** Decorations appear only on single-layer tiles
  (`layers.len() == 1`), stopping clutter from floating over water or
  lower-ground edges while letting biomes that share a ground blend across
  their boundary. For each eligible tile and decoration kind, a hash of the
  canonical tile, the kind and a draw index decides whether the tile shows one
  and its offset snapped to whole art pixels (`0..16` px, keeping the grid of
  [ART.md](../ART.md)). When `density > 1.0`, the kind runs multiple
  independent draws (or a small Poisson draw) so tiles can hold several
  decorations without looking regular. Decorations skip tiles occupied by a
  prop (or at least impassable props, configurable per kind) so clutter does
  not poke out beneath rocks, boulders or walls, while still growing on the
  free tiles under a tree's canopy.
- **Drawing.** Decoration is drawn in textured terrain view only, after all
  visible chunks' ground layers and before `Ground` props—in a separate pass
  over visible chunks so an overhanging decoration is never overwritten by a
  neighbouring chunk's ground. It is built per chunk and cached on the GPU
  under the same `ChunkCache` invalidation rule, using a GPU look table and
  `SeasonUniform` (as `TerrainPipeline` does) so changing season rebuilds
  nothing. Decoration uses looks and seasonal variants like any sprite.
- **Prop or decoration.** If an actor could ever step around it, hide behind
  it, see it, pick it or eat it, it is a prop. Otherwise it is decoration. A
  forageable herb is a prop; a tuft of grass is decoration.
- **Default content.** The flat props of the default table that no actor will
  use (`grass_tuft`, `wildflower`, `pebbles`) move to decoration, freeing the
  prop slot on their tiles. `SpriteLayer::Ground` stays in the engine (with its
  tests) for future flat props such as forageables, puddles or rugs.

[Presentation never affects the simulation](../INVARIANTS.md#presentation-never-affects-the-simulation)
holds, because decoration exists only in the renderer.

### 4. Placement that reads the terrain

Generation would let a prop kind's density depend on more than its biome:

- a field, through a curve, such as fewer trees as elevation rises;
- the distance to water or to the edge of the biome, for reeds on shores and
  flowers along forest edges;
- another kind's density, for undergrowth under groves.

This part changes generated worlds, which is acceptable before saves exist. It
is larger than the others and needs its own spec. Decoration can inherit only
terrain-readable conditions (fields and immediate neighbourhood), because
presentation builds chunks from `&Terrain` alone without `worldgen`'s global
passes or private variation noise.

## Alternatives considered

- **One prop kind per look.** Works today, but each look becomes a simulation
  identity that saves, perception and later actors must carry. Looks are
  presentation.
- **Choosing the look at generation and storing it in the tile.** It would add
  a field to every tile and tie saves to the art: adding a look to a sprite
  would change what existing saves show or invalidate them. The M1 spec
  already lets presentation derive purely visual variety from position.
- **Runtime horizontal mirroring in the shader.** Flipping sprites at draw time
  breaks the top-left lighting and cast shadows of [ART.md](../ART.md), adds
  anchor-versus-footprint ambiguity and overhang asymmetry, and still reads as
  mirrored twins on large props. Authoring genuine variations in
  `_assets_custom/` (or flipping verified flat clutter offline or at cook time)
  looks better and keeps the container and renderer simpler.
- **Several props per tile.** It would make footprints, navigation and the
  terrain format more complex, for clutter that the simulation does not need.

## Open questions

- **The seed in the hash.** Without a seed, two worlds show the same look where
  their biomes match. The blocker noted in [STATUS.md](../STATUS.md) is the
  float fields in the generation parameters, not the seed itself: storing a
  per-space `seed: u64` on `Terrain` preserves `Eq` and state hashing, varies
  looks across worlds, and separates future spaces (interiors, dungeons).
- **Decoration variation: shared noise or terrain fields.** `worldgen`'s
  seamless noise is private to `worldgen`. Decoration variation can either
  share a small seamless noise helper in `core` (seeded from `Terrain`) or
  modulate density from the smooth fields already on every tile (`vegetation`,
  `moisture`).
- **When.** Parts 1 and 2 fit alongside or right after item 7, once a survey of
  the pack shows what looks it already offers and where `_assets_custom/`
  variations are needed. Part 3 follows in its own PR. Part 4 belongs to a
  later milestone, alongside passes such as rivers or oceanicity that already
  compute distance to water.

## If adopted

- [CONTEXT.md](../CONTEXT.md) gains **look** and **decoration**.
- [ARCHITECTURE.md](../ARCHITECTURE.md) or the M1 spec describes looks in the
  container and decoration in rendering.
- [ROADMAP.md](../ROADMAP.md) places each part.
- This file is deleted.

<!-- size-reviewed: 11043 -->
