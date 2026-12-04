//! Game content: the kinds and their schema, loading, validation, the versioned immutable store and the model of live
//! reload (`docs/spec/content/format.md`, `docs/spec/content/reload.md`).
//!
//! A [`Content`] is one version: the files it was built from ([`Source`]), a table per kind and the derived indexes,
//! each shared through an `Arc` with the versions that did not change it, typed IDs, definitions that are not `Clone`.
//! Readers see a version through a [`View`] of the parts they declared ([`declare_reads!`]), borrow definitions for
//! one step and keep only their IDs.
//!
//! A version comes from a folder ([`load`]), from content built in code ([`ContentBuilder`]), or from a [`ChangeSet`]
//! applied to another version ([`prepare`]); all go through the same checks and report every [`Problem`] with its
//! file, line, field and reason. [`prepare`] also says what changed, per part ([`Diff`]). [`Versions`] keeps the
//! versions a server retains, its development overlay, the staged dry run and the change sets of rollbacks; the host
//! and the simulator share it.
//!
//! Kinds: [`MapDef`] (with its [`Grid`]), [`PortalDef`] and [`WorldSettings`].

mod assemble;
mod builder;
mod diff;
mod digest;
mod grid;
pub mod index;
mod kinds;
mod load;
pub mod parts;
mod prepare;
pub mod probe;
mod problem;
pub mod reload;
mod source;
mod table;
pub mod testing;
mod version;
mod versions;
mod view;

pub use builder::{BUILDER_MAPS, BUILDER_PORTALS, ContentBuilder};
pub use diff::{Changes, Diff, Touched};
pub use digest::fnv1a;
pub use grid::{CellFlags, CellPos, Grid, GridError, TextGridError};
pub use index::PortalsOn;
pub use kinds::format::{FORMAT, FormatDoc};
pub use kinds::map::{MapAttributesRef, MapDef, MapDoc, MapFlag, MapFlags};
pub use kinds::portal::{Destination, PortalDef, PortalDoc};
pub use kinds::world::{
    BaseSpeedDoc, MapsDoc, Place, PlaceDoc, PortalRulesDoc, SavesDoc, StartDoc, StartPoint, WalkDoc, WalkRules,
    WorldDoc, WorldSettings, WorldSettingsRef,
};
pub use load::{load, load_version, read_folder, read_folder_under, read_folder_with};
pub use parts::{Declared, ReadsNow, ReadsPinned};
pub use prepare::{Prepared, Timings, prepare};
pub use problem::{Location, Problem, Reason, Refused};
pub use source::{
    ChangeSet, FORMAT_FILE, GRID_EXTENSION, GRIDS_FOLDER, MAPS_FOLDER, PORTALS_FOLDER, Source, WORLD_FILE, grid_path,
};
pub use table::{Definition, Table};
pub use version::{Content, ContentVersion};
pub use versions::{Committed, Origin, PlanId, Rollback, RollbackError, StageError, VersionInfo, Versions};
pub use view::{PinnedView, ReadLog, ReadRecord, View};
