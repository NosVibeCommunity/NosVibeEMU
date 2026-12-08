//! Importer: reads a user's own client files, and the reference server's data where the owner allows it, into the
//! content format of `crates/content` (`docs/spec/content/format.md`, "Importer"). Nothing it reads is in this
//! repository; its tests build small synthetic inputs.

pub mod archive;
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
pub mod upgrades;
