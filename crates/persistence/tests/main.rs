//! The one integration-test binary of `persistence` (`AGENTS.md` §5).
//!
//! `repositories` is the suite every backend passes: each case runs once against [`MemoryStore`] and once against a
//! scratch PostgreSQL database of its own (`persistence::scratch`), created before the case and dropped after it,
//! even when the case panics.
//!
//! [`MemoryStore`]: persistence::MemoryStore

mod bazaar;
mod credential;
mod drops;
mod families;
mod gold;
mod items;
mod launcher;
mod mail;
mod mates;
mod names;
mod postgres;
mod repositories;
mod support;
mod time;
mod transfers;
