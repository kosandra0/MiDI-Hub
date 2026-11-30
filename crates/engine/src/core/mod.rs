pub mod error;
pub mod message;
pub mod model;
pub mod parser;

pub use error::{ErrorCode, MidiError, Result};
pub use message::{Message, MessageClass};
pub use model::*;
