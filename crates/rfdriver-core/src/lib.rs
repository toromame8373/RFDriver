//! RFDriver core types and pure logic.
//!
//! The driver outputs TS only. Program guide, captions, data broadcast and
//! playback belong to the frontend; recording reservations belong to a
//! background process. This crate contains no real-tuner control and no
//! card/decryption handling.

pub mod arbiter;
pub mod config;
pub mod error;
pub mod log;
pub mod protocol;
pub mod token;
pub mod types;

pub use error::{ErrorCode, RfError, Stage};
pub use types::{BroadcastSystem, Capability, Purpose, SignalStatus, TunerInfo};
