//! MIDI Hub engine: message model, processing pipeline, routing runtime,
//! backends and persistence. It has no UI dependency.
pub mod backend;
pub mod config;
pub mod core;
pub mod diagnostics;
pub mod engine;
