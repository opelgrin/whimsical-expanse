# Status

Where the work stands, for someone starting a session. Not the plan (see the
[roadmap](ROADMAP.md), which also records what is done) and not the history (git).
Rewrite it, never append. The pull request that finishes a work item updates it.

- **Updated:** 2026-11-29
- **Milestone:** [M1: A world to explore](ROADMAP.md#m1-a-world-to-explore),
  refined in [its spec](specs/M1.md). M0 is done.
- **Last:** refactored obstacles into props: both biomes and props now define
  relative movement penalties (or impassable) and vision obstruction, cached
  per tile and combined multiplicatively. Prop sprites also declare a vertical
  draw layer (`Ground` vs `Standing`), the stand-in wanderer slows down on
  penalized tiles, the debug prop layer shades footprints by passability, and
  the tile inspector shows effective movement and vision obstruction.
- **Next:** item 6, calendar and seasons.
- **Open:** the terrain does not yet record the seed and generation
  parameters it came from, as the spec asks. Nothing reads them, and the
  parameters hold floats, which the world's `Eq` and state hash cannot
  include as they stand. To settle before saves exist.
