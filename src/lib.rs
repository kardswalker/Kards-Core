//! Offline match rules, protocol mirroring, AI, and replay validation.

mod afk_bridge;
pub mod ai;
pub mod blueprint;
mod client_data;
pub mod codec;
pub mod models;
pub mod pvp_replay;
mod util;

pub use afk_bridge::run as run_bridge;
pub use client_data::ClientData;
pub use headless_core as rules;
pub use kards_core as vm;
