//! Game content: the kinds and their schema, loading, validation and the versioned immutable store
//! (`docs/spec/content/format.md`). Live reload (change set, prepare, plan, commit at a barrier, reconcile, report,
//! rollback) is Phase 3; the reload policies it applies are declared here already ([`reload`]).
//!
//! A [`Content`] is one version: a table per kind, each shared through an `Arc`, typed IDs, definitions that are not
//! `Clone`. Code borrows definitions for one step and keeps only their IDs. A version comes from a directory
//! ([`load`]) or, in tests, from [`ContentBuilder`]; both go through the same checks and report every
//! [`Problem`] with its file, line, field and reason.
//!
//! Kinds of Phase 2: [`MapDef`] (with its [`Grid`]), [`PortalDef`] and [`WorldSettings`].

mod assemble;
mod builder;
mod grid;
mod kinds;
mod load;
mod problem;
pub mod reload;
mod table;
pub mod testing;
mod version;

pub use builder::ContentBuilder;
pub use grid::{CellFlags, CellPos, Grid, GridError, TextGridError};
pub use kinds::map::{MapDef, MapDoc, MapFlag, MapFlags};
pub use kinds::portal::{Destination, PortalDef, PortalDoc, Portals};
pub use kinds::world::{
    BaseSpeedDoc, MapsDoc, Place, PlaceDoc, PortalRulesDoc, SavesDoc, StartDoc, StartPoint, WalkDoc, WalkRules,
    WorldDoc, WorldSettings,
};
pub use load::{GRID_EXTENSION, GRIDS_FOLDER, MAPS_FOLDER, PORTALS_FOLDER, WORLD_FILE, load, load_version};
pub use problem::{Location, Problem, Reason, Refused};
pub use table::{Definition, Table};
pub use version::{Content, ContentVersion};
