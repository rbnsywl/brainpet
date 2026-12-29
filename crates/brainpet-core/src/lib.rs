//! Shared logic for BrainPet: SQLite storage, the pet engine, and the
//! Markdown vault. Used by both `pet` (CLI) and `brainpet-widget` (GUI).

pub mod config;
mod db;
pub mod error;
pub mod paths;
pub mod pet;
pub mod store;
pub mod time;
mod vault;

pub use config::{Config, WidgetTheme};
pub use error::{Error, Result};
pub use paths::Paths;
pub use pet::{Pet, PetState, Reaction, Stage};
pub use store::{BrainPet, FocusSession, Note, SearchHit, SearchKind, Status, Todo};
