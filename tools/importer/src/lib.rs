//! Importer: turns the client's files (`data/client/`) and its own hand-written inputs (`data/importer/`) into the
//! generated part of the game data (`data/`), in the content format of `crates/content`
//! (`docs/spec/content/import.md`); unpacks the client's archives. Its tests build small synthetic inputs.

pub mod archive;
pub mod build;
pub mod capture;
pub mod cli;
pub mod dat;
pub mod economy;
pub mod gamedata;
pub mod maps;
pub mod portals;
pub mod publish;
pub mod reference;
pub mod shops;
pub mod social;
pub mod tables;
pub mod text_archive;
pub mod unpack;
pub mod upgrades;
