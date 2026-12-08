//! The one integration-test binary of the importer (`AGENTS.md` §5). Every input is synthetic: small hand-written
//! client files, captures and content written by the tests (or `synthetic-content/`), never the game data of `data/`.

mod archive;
mod build;
mod capture;
mod cli;
mod gamedata;
mod support;
mod text_archive;
