//! The one effect model for everything that changes combat or stats, and the decoders that turn raw game data
//! (BCards, shell lines, cellon lines; runes and tattoos are BCards) into it (plan §8.1, phase 4 "Effects").
//!
//! - [`Effect`]: what ([`EffectKind`]), when ([`Activation`]), under which [`Condition`], how sources stack
//!   ([`Stacking`]), how sure ([`Verification`]), its typed numbers ([`Args`]) and its [`Origin`].
//! - [`StatId`], [`Bucket`], [`StateFlag`], [`TriggerEvent`], [`Action`], [`SpecialId`]: the closed vocabularies,
//!   each with stable names.
//! - [`decode`]: a raw BCard in its [`Container`] into a [`Decoded`], by server id and container through the decode
//!   table (one row per server id, 1,314 rows), never by text or sign arithmetic (D60). [`decode::shell`] and
//!   [`decode::cellon`] do the same for shell and cellon lines.
//! - [`Coverage`]: how often the content uses each id, and what the table makes of it.
//!
//! The crate is deterministic and does no I/O. `docs/spec/combat/effects.md` is generated from the table
//! (`cargo run -p effects --example catalogue`).

mod action;
mod bucket;
pub mod catalogue;
mod condition;
mod container;
mod coverage;
pub mod decode;
mod model;
mod named;
mod options;
mod raw;
mod stat_id;
mod state;
mod value;

pub use action::{
    Action, Bar, Basis, BossScript, Cleanse, ExtraHit, MonsterHook, Movement, Party, Pool, Reflect, RunePower,
    ShellDebuff, SpecialId, Summon, TriggerEvent,
};
pub use bucket::{Bucket, Stage};
pub use condition::Condition;
pub use container::{CardBlock, CastType, Container, WornSide};
pub use coverage::{Coverage, CoverageClass, CoverageEntry, CoverageTotals};
pub use decode::{DecodeError, Decoded, Reference, decode};
pub use model::{
    Activation, Arg, Args, CastTarget, Effect, EffectKind, Evidence, Inert, Op, Origin, Stacking, Verification,
};
pub use options::{CellonOption, ShellOption};
pub use raw::{BCardId, RawBCard, Scale, ServerId, Sign};
pub use stat_id::{StatGroup, StatId};
pub use state::StateFlag;
pub use value::Value;
