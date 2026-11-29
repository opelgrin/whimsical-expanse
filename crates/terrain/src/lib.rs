//! The terrain: a space's tiles, stored in chunks, with their fields, biome
//! and props, and the biome table that gives them meaning.
//!
//! After genesis the terrain is data. Nothing recomputes what a tile holds from
//! the seed. Chunks are shared behind immutable pointers, so presentation can
//! hold the terrain without copying it, and a change replaces only the chunks
//! it touches.

mod biome;
mod chunks;
mod climate;
mod field;
mod prop;
mod tile;

pub use biome::{
    Biome, BiomeDefinition, BiomeProp, BiomePropDefinition, BiomeTable, FieldRanges,
    InvalidBiomeTable, PropKind, PropKindDefinition, PropProblem, Variation,
};
pub use chunks::{CHUNK_SIZE, ChunkPos, ChunkStamp, Terrain};
pub use climate::{Latitude, TimeOfYear, temperature_at};
pub use field::{
    Field, Fields, HIGHEST_CELSIUS, LOWEST_CELSIUS, SEA_LEVEL, temperature_from_celsius,
};
pub use prop::{
    Footprint, InvalidFootprint, Movement, MovementDefinition, PlacementError, SpriteLayer,
    VisionObstruction,
};
pub use tile::{BiomeIndex, PartOffset, PropCell, PropIndex, Tile};
