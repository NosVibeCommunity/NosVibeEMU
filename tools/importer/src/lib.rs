//! Importer: turns the client's files (`data/client/`) and its own hand-written inputs (`data/importer/`) into the
//! generated part of the game data (`data/`), in the content format of `crates/content`
//! (`docs/spec/content/import.md`); unpacks the client's archives. Its tests build small synthetic inputs.

pub mod archive;
pub mod build;
pub mod capture;
pub mod cli;
pub mod dat;
pub mod gamedata;
pub mod maps;
pub mod publish;
pub mod text_archive;
pub mod unpack;
