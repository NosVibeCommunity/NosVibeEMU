//! [`Error`]: why a scenario step failed, in either mode.

use crate::fixture::FixtureError;
use core::fmt;
use testkit::sim::SimError;

/// Why a step of a scenario failed. A script sees it as a Luau error with this text.
#[derive(Debug)]
pub enum Error {
    /// A fixture is missing or wrong.
    Fixture(FixtureError),
    /// The simulator refused a call.
    Sim(SimError),
    /// The headless client failed (live mode).
    Client(testkit::client::ClientError),
    /// The server's MCP endpoint did not answer (live mode).
    Mcp(control::client::ClientError),
    /// The login server refused the fixture's account (live mode): its `failc` reason.
    LoginRefused(String),
    /// A command answered an error.
    Command {
        /// The command.
        name: String,
        /// Its answer.
        message: String,
    },
    /// The simulator has no command of this name: it runs the shards' commands only. The host's (`fixture.apply`,
    /// `time.*`, `wait.*`, ...) run live only; scripts reach their effect through the API (`quick_login`, `time.*`,
    /// `expect`).
    NotInSimulator(String),
    /// A command answered something that is not JSON (a bug in the command).
    NotJson(String),
    /// No packet with this header came in time.
    NoPacket {
        /// The header waited for.
        header: String,
        /// How long, in milliseconds (live mode; the simulator never waits).
        within_ms: u64,
        /// Whether the connection is closed.
        closed: bool,
        /// The headers of the packets received and not read yet, in order.
        unread: Vec<String>,
    },
    /// The next packet does not have the header the script said it would (`expect_next`).
    NotNext {
        /// The header the script expected.
        header: String,
        /// The packet that came first.
        line: String,
    },
    /// A packet came that the script said would not.
    Unwanted {
        /// The packet.
        line: String,
    },
    /// A packet does not fit the shape registered for its header (a bug in the shape or in the packet).
    Shape {
        /// The packet.
        line: String,
        /// What does not fit.
        why: &'static str,
    },
    /// The script used the API wrongly; the text says how.
    Usage(String),
    /// The client already left.
    Left(String),
    /// The world sent the client no channel move to follow (no `mz` before its connection closed).
    NoMove(String),
    /// The client's channel move was followed already: the lobby takes its ticket once.
    TicketUsed(String),
    /// The world did not let a client go in time (live mode).
    StillThere(String),
    /// The saves a clock advance caused were not answered in time (live mode); the character.
    SavesPending(String),
    /// The run reached its wall-clock limit while it waited.
    OutOfTime,
    /// A signal stopped the run ([`crate::cancel`]).
    Interrupted,
    /// A step failed, and undoing what it may have done failed too (live mode: letting the clock run again after a
    /// freeze cut short).
    Undo {
        /// Why the step failed.
        error: Box<Error>,
        /// Why the undoing failed.
        undo: Box<Error>,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fixture(error) => write!(f, "fixture: {error}"),
            Self::Sim(error) => write!(f, "simulator: {error}"),
            Self::Client(error) => write!(f, "client: {error}"),
            Self::Mcp(error) => write!(f, "MCP: {error}"),
            Self::LoginRefused(reason) => write!(f, "the login server refused the account: {reason}"),
            Self::Command { name, message } => write!(f, "{name}: {message}"),
            Self::NotInSimulator(name) => write!(
                f,
                "no command `{name}` in the simulator, which runs the shards' commands only (the host's commands run \
                 live only; quick_login and time.* cover the fixtures and the clock)"
            ),
            Self::NotJson(name) => write!(f, "`{name}` answered something that is not JSON"),
            Self::NoPacket {
                header,
                within_ms,
                closed,
                unread,
            } => {
                write!(f, "no `{header}` packet")?;
                if *within_ms > 0 {
                    write!(f, " within {within_ms} ms")?;
                }
                if *closed {
                    f.write_str(" (the connection is closed)")?;
                }
                if unread.is_empty() {
                    f.write_str("; nothing else unread")
                } else {
                    write!(f, "; unread: {}", unread.join(" "))
                }
            }
            Self::NotNext { header, line } => write!(f, "the next packet is not `{header}`: {line}"),
            Self::Unwanted { line } => write!(f, "a packet came that should not: {line}"),
            Self::Shape { line, why } => write!(f, "the packet does not fit its shape ({why}): {line}"),
            Self::Usage(text) => f.write_str(text),
            Self::Left(name) => write!(f, "{name} already left"),
            Self::NoMove(name) => write!(f, "the world sent {name} no channel move (`mz`) to follow"),
            Self::TicketUsed(name) => write!(
                f,
                "{name}'s channel move was followed already: the lobby takes its ticket once"
            ),
            Self::StillThere(name) => write!(f, "the world did not let {name} go in time"),
            Self::SavesPending(name) => write!(
                f,
                "the saves of {name} the clock advance caused were not answered in time"
            ),
            Self::OutOfTime => f.write_str("the scenario ran past its wall-clock limit while it waited"),
            Self::Interrupted => f.write_str(crate::cancel::INTERRUPTED),
            Self::Undo { error, undo } => write!(f, "{error}; teardown: {undo}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<FixtureError> for Error {
    fn from(error: FixtureError) -> Self {
        Self::Fixture(error)
    }
}

impl From<SimError> for Error {
    fn from(error: SimError) -> Self {
        Self::Sim(error)
    }
}

impl From<testkit::client::ClientError> for Error {
    fn from(error: testkit::client::ClientError) -> Self {
        Self::Client(error)
    }
}

impl From<control::client::ClientError> for Error {
    fn from(error: control::client::ClientError) -> Self {
        Self::Mcp(error)
    }
}

impl From<Error> for mlua::Error {
    fn from(error: Error) -> Self {
        Self::external(error)
    }
}
