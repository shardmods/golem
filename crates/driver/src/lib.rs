//! golem-driver: sockets, clocks and control for golem bots.
//!
//! * [`Runtime`] runs many bots on a few threads (one epoll shard per core).
//! * [`Bot`] is the handle a program drives a bot with: input events in, state out.
//! * [`serve`] exposes the same over newline-delimited JSON for other languages and for agents.
//!
//! README.md has the API with examples; TIMING.md documents the timing model.
pub mod actions;
pub mod blocking;
pub mod bot;
pub mod keys;
pub mod mouse;
pub mod observe;
pub mod query;
pub mod replay;
pub mod requests;
pub mod resolve;
pub mod runtime;
pub mod serve;
pub mod shard;
pub mod stream;
pub mod timing;

pub use actions::Action;
pub use bot::{BotConfig, BotCore, BotId, ChunkCost, Condition, Event, FlushMode, Phase, SectionCompile, WaitResult};
pub use golem_client::input::InputEvent;
pub use golem_proto::Version;
pub use requests::Account;
pub use runtime::{Bot, Error, Runtime, RuntimeConfig};
pub use timing::{FrameModel, FrameRate};
