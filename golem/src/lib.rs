//! golem: a from-scratch, headless Minecraft 26.x client whose serverbound byte stream is
//! verified identical to the vanilla client's.
pub mod wire;
pub mod nbt;
pub mod version;
mod version_gen;
pub mod net;
pub mod data;
pub mod tape;
