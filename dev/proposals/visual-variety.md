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
- No change to the terrain format or to what a save will store, for the first
  three parts.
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

- **Asset side.** A sprite entry in the container holds looks, then seasonal
  variants, then frames. Each look has its own rectangle and anchor. The
  recipe, and later the region mapping of item 7, lists the looks of an ID.
  Content does not change: a prop kind still names one sprite ID.
- **Choice.** The renderer chooses the look from a hash of the prop's anchor
  tile and the sprite ID, modulo the number of looks. The look does not depend
  on the season, so a tree keeps its shape all year.
- **Weights.** A look may have a weight, so that a rare shape, such as a
  dead tree among living ones, stays rare.
- **Footprint.** All looks of a sprite share the prop kind's footprint. Their
  images may differ in size; the overhang already uses the largest sprite.
- **Mirroring.** A sprite may be marked as mirrorable, which doubles its looks
  by flipping each one horizontally in the shader. It is off by default,
  because a mirrored sprite with a cast shadow is lit from the wrong side.
- **Placeholders.** The placeholder recipes give some sprites two or three
  looks, such as a shifted pattern, so tests and the game exercise the choice
  without the pack.

### 2. Interior looks of a ground

- A ground's block may come with extra full tiles: looks used only where all
  eight neighbours are at its layer or above (mask 255). The other 46 shapes
  keep one image each.
- The terrain mesh chooses the look from a hash of the tile position and the
  ground, and records it in the instance. `block_and_flags` has 14 free bits
  above the season mode, enough for a look index. The cached chunk is built
  once, so the choice costs nothing per frame.
- Weights work as for sprites, so a plain tile can be common and a tile with
  stones rare.
- [ART.md](../ART.md) already asks for three or four interior variations per
  ground; this part gives them a place.

### 3. Decoration

A new term, **decoration**: flat clutter drawn by presentation only. It is not
in the terrain, has no movement or vision obstruction, and actors never
perceive it.

- **Content.** Each biome lists its decoration kinds: a sprite ID, a density,
  and an optional variation, as for props. The game binary gives the list to
  presentation with the seasonal style. The engine still names no decoration.
- **Placement.** For each tile and each decoration kind of its biome, a hash
  of the tile, the kind and a draw index decides whether the tile shows one,
  and where it sits within the tile. A tile may show several decorations. A
  decoration may sit on a tile that a prop occupies; the prop is drawn over it.
- **Drawing.** Decoration is drawn after the ground and before `Ground`
  props. It is built per chunk and cached with the terrain instances, under
  the same invalidation rule, so a chunk changed by farming or building
  redraws its decoration. Decoration uses looks and seasonal variants like
  any sprite.
- **Prop or decoration.** If an actor could ever step around it, hide behind
  it, see it, pick it or eat it, it is a prop. Otherwise it is decoration. A
  forageable herb is a prop; a tuft of grass is decoration.
- **Default content.** The flat props of the default table that no actor
  will use move to decoration, which frees the prop slot on their tiles.

[Presentation never affects the simulation](../INVARIANTS.md#presentation-never-affects-the-simulation)
holds, because decoration exists only in the renderer.

### 4. Placement that reads the terrain

Generation would let a prop kind's density depend on more than its biome:

- a field, through a curve, such as fewer trees as elevation rises;
- the distance to water or to the edge of the biome, for reeds on shores and
  flowers along forest edges;
- another kind's density, for undergrowth under groves.

This part changes generated worlds, which is acceptable before saves exist. It
is larger than the others and needs its own spec. Decoration would take the
same options once props have them.

## Alternatives considered

- **One prop kind per look.** Works today, but each look becomes a simulation
  identity that saves, perception and later actors must carry. Looks are
  presentation.
- **Choosing the look at generation and storing it in the tile.** It would add
  a field to every tile and tie saves to the art: adding a look to a sprite
  would change what existing saves show or invalidate them. The M1 spec
  already lets presentation derive purely visual variety from position.
- **Several props per tile.** It would make footprints, navigation and the
  terrain format more complex, for clutter that the simulation does not need.

## Open questions

- **The seed in the hash.** With the position alone, two worlds show the same
  look at the same tile when their biomes match there. The terrain does not
  yet record its seed (see [STATUS.md](../STATUS.md)). Adding the seed when it
  does changes no rule here.
- **Decoration by biome or by ground.** By biome lets a forest and a meadow
  that share a ground differ by their clutter. By ground keeps the renderer
  free of the biome table. This proposal chooses biome.
- **Decoration near a ground edge.** A decoration on a tile at a transition
  can sit over the neighbouring ground's edge. Either accept it, or allow
  decoration only on tiles whose 3×3 neighbourhood shares one ground.
- **When.** Parts 1 and 2 fit with item 7, when the pack's art shows how many
  looks it offers. Part 3 can follow. Part 4 belongs to a later milestone.

## If adopted

- [CONTEXT.md](../CONTEXT.md) gains **look** and **decoration**.
- [ARCHITECTURE.md](../ARCHITECTURE.md) or the M1 spec describes looks in the
  container and decoration in rendering.
- [ROADMAP.md](../ROADMAP.md) places each part.
- This file is deleted.
