//! Everything before the world: sessions, the login, the server list, the channel handshake and the character screen
//! (decision 0004, `docs/decisions/0004-lobby-crate.md`).
//!
//! [`Lobby::start`] binds the login port and one port per channel (through `net`) and runs the flows of
//! `docs/spec/connection/login.md`, `docs/spec/connection/sessions.md` and `docs/spec/characters/selection.md` on
//! every connection. A character that enters the game is handed to the world as a [`WorldEntry`] through the
//! server's [`WorldGate`].

mod channel;
mod config;
mod launcher;
mod lobby;
mod login;
pub mod random;
pub mod rules;
mod sessions;
mod texts;
mod world;

pub use config::{ChannelConfig, Limits, LobbyConfig, Starting, Timeouts};
pub use launcher::{DEFAULT_CODE_LIFETIME, IssueCodeError, issue_launcher_code};
pub use lobby::{Lobby, RunningLobby, Stopped};
pub use login::{CLIENT_RECEIVE_BUFFER, ServerListTooLong, check_server_list, largest_server_list};
pub use sessions::{
    ClaimError, IssueError, LoginMethod, Session, SessionGuard, SessionState, Sessions, SignedIn, Ticket,
};
pub use texts::Texts;
pub use world::{WorldEntry, WorldExit, WorldGate, WorldRefused};
