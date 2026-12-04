//! [`Backend`]: what a script's world is, in each mode. The scenario API ([`crate::api`]) is written once over it;
//! [`sim::SimBackend`] runs the real game code in the simulator, [`live::LiveBackend`] drives a running dev server
//! with the headless client and MCP.

pub mod live;
pub mod sim;
pub mod sim_content;

use crate::error::Error;
use crate::fixture::Fixture;
use control::{Commands, CommandsBuilder};
use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::sync::OnceLock;
use std::time::Instant;

/// The dotted name of a command a script names by its name, alias or MCP tool name: the content commands, and the
/// game's and the world's commands as the server registers them. `None` for a name none of them has (a host command
/// of the server's: sent as given).
#[must_use]
pub fn command_name(name: &str) -> Option<&'static str> {
    if let Some(dotted) = sim_content::content_command(name) {
        return Some(dotted);
    }
    static COMMANDS: OnceLock<Option<Commands>> = OnceLock::new();
    let commands = COMMANDS.get_or_init(|| {
        let mut systems = game::builder();
        systems.add(runtime::WORLD_COMMANDS, runtime::register_world_commands);
        let registry = systems.build().ok()?;
        let mut commands = CommandsBuilder::new(control::Mode::Development);
        commands.shard_commands(&registry);
        commands.build().ok()
    });
    let commands = commands.as_ref()?;
    commands
        .get(name)
        .or_else(|| commands.by_tool(name))
        .map(|command| command.name)
}

/// A client of a script, numbered from 0 in the order it entered.
pub type ClientId = usize;

/// Where a script runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// In process, on virtual time.
    Simulator,
    /// Against a running server, over TCP and MCP.
    Live,
}

impl Mode {
    /// Its name in reports.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Simulator => "simulator",
            Self::Live => "live",
        }
    }
}

/// What a script asks of its world before anything runs (`setup`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    /// How many channels, numbered from 1.
    pub channels: u8,
    /// The world's seed (the simulator's; a live server keeps its own).
    pub seed: u64,
}

impl Default for Setup {
    /// One channel, seed 1.
    fn default() -> Self {
        Self { channels: 1, seed: 1 }
    }
}

/// What applying a fixture made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    /// The account.
    pub account: u64,
}

/// The line that follows a map join in a client's stream, so a reader knows the join ended (it never reaches a
/// script): right after the output of the step that joined the character (the step whose output to it holds a
/// `c_info`), in both modes. Live, a development server writes it for the characters the backend names before they
/// enter (`packets.mark_joins`); the simulator puts it at the same place
/// (`testkit::sim::Simulator::mark_join_ends`). No other client is ever sent such a header.
pub const JOIN_END: &str = runtime::JOIN_END;

/// A client that entered the world.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entered {
    /// Its number.
    pub client: ClientId,
    /// Its account.
    pub account: u64,
    /// Its character.
    pub character: u64,
    /// Its character's name.
    pub name: String,
    /// What it received while entering and nobody read yet (live mode reads up to the map join's first packet; the
    /// rest of the join, up to [`JOIN_END`], comes through [`Backend::receive`]).
    pub received: Vec<String>,
}

/// A script's world.
pub trait Backend {
    /// The mode.
    fn mode(&self) -> Mode;

    /// When the run must end (its wall-clock limit): every wait of the backend is cut there, and a wait it cuts
    /// fails with [`Error::OutOfTime`]. The simulator never waits.
    fn set_deadline(&mut self, _deadline: Instant) {}

    /// Lays the world out; only before anything else.
    ///
    /// # Errors
    /// [`Error::Usage`] when the world already runs.
    fn setup(&mut self, setup: Setup) -> Result<(), Error>;

    /// Puts an account and its characters in the fixture's state (`fixture.apply`).
    ///
    /// # Errors
    /// [`Error`] when the fixture is refused.
    fn apply(&mut self, fixture: &Fixture) -> Result<Applied, Error>;

    /// Enters the world with the fixture's account and the character in `slot`, on `channel`.
    ///
    /// # Errors
    /// [`Error`] when the login or the entry fails.
    fn enter(&mut self, fixture: &Fixture, slot: u8, channel: u8) -> Result<Entered, Error>;

    /// The client sends a packet line.
    ///
    /// # Errors
    /// [`Error`] when the connection fails or is closed.
    fn send(&mut self, client: ClientId, line: &str) -> Result<(), Error>;

    /// Appends what the client received to `into`; whether anything came. The simulator never waits: what the world
    /// sends without time passing has arrived when a call returns. Live mode waits until something comes or
    /// `deadline` passes.
    ///
    /// # Errors
    /// [`Error`] when the connection fails.
    fn receive(&mut self, client: ClientId, deadline: Instant, into: &mut VecDeque<String>) -> Result<bool, Error>;

    /// Whether the client's connection is closed.
    fn is_closed(&self, client: ClientId) -> bool;

    /// The client follows the channel move the world sent it (`mz`, after which the world closed its connection): it
    /// connects to the channel `mz` names with its session's key and `DAC`, and enters the world there with the same
    /// character. The new client, and its channel.
    ///
    /// # Errors
    /// [`Error::NoMove`] when the world sent the client no move; [`Error`] when the entry fails.
    fn follow(&mut self, client: ClientId) -> Result<(Entered, u8), Error>;

    /// The client's connection ends; returns once the world let it go (its final save included).
    ///
    /// # Errors
    /// [`Error`] when the world does not let it go in time.
    fn leave(&mut self, client: ClientId) -> Result<(), Error>;

    /// Runs a command with JSON arguments; its JSON answer.
    ///
    /// # Errors
    /// [`Error::Command`] with the command's error, or why it did not run.
    fn command(&mut self, name: &str, args: Map<String, Value>) -> Result<Value, Error>;

    /// Moves the world's clock forward by `ms` in one jump (`docs/spec/toolkit/scenarios.md` §2): everything due by
    /// then runs once, at the new time, and what it caused is done when it returns (live: its saves answered). The
    /// time it shows then, in milliseconds.
    ///
    /// # Errors
    /// [`Error`] when the clock cannot move.
    fn advance(&mut self, ms: u64) -> Result<u64, Error>;

    /// The time the world's clock shows, in milliseconds.
    ///
    /// # Errors
    /// [`Error`] when it cannot be read.
    fn now(&mut self) -> Result<u64, Error>;

    /// Ends the script's world: the simulator gives its transcript; live mode lets every client go.
    ///
    /// # Errors
    /// [`Error`] when the world does not let the clients go.
    fn finish(&mut self) -> Result<Option<String>, Error>;
}
