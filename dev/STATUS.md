# Status

Where the work stands, for someone starting a session. Not the plan (see the
[roadmap](ROADMAP.md), which also records what is done) and not the history (git).
Rewrite it, never append. The pull request that finishes a work item updates it.

- **Updated:** 2026-12-01
- **Milestone:** [M1: A world to explore](ROADMAP.md#m1-a-world-to-explore),
  refined in [its spec](specs/M1.md). M0 is done.
- **Last:** item 6, calendar and seasons: `Season`, `Calendar`, and `Date` in
  `core`, replacing `TimeOfYear`; seasonal terrain shader lookup and sprite
  variant selection respecting southern-hemisphere inversion and the content
  seasonless swing threshold; date, local season, temperature, and fast-forward
  controls in the debug overlay; `--ticks-per-day`, `--days-per-season`, and
  `--season` CLI flags; and unified `Autumn` naming.
- **Next:** item 7, the real pack, locally.
- **Open:** the terrain does not yet record the seed and generation
  parameters it came from, as the spec asks. Nothing reads them, and the
  parameters hold floats, which the world's `Eq` and state hash cannot
  include as they stand. To settle before saves exist.
