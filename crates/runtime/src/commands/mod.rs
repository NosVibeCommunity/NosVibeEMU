//! The runtime's part of the commands (`docs/spec/toolkit/commands.md`): the way to the shards for the front ends
//! ([`control::Dispatch`]), the world's commands the shards run ([`world`]), and the host's commands, whose state is
//! the host's own: sessions, captures, the clock ([`host`]); the measurements: step times and memory ([`metrics`]);
//! and the recorder ([`record`]).

mod economy;
mod host;
mod metrics;
mod record;
mod transfers;
mod world;

pub(crate) use economy::register_economy;
pub use host::{CLOCK_BUSY, CLOCK_RUNS, MAX_ADVANCE_MS, UNSETTLED};
pub(crate) use host::{register_host, spec};
pub(crate) use metrics::register_metrics;
pub(crate) use record::register_record;
pub use world::{WORLD_COMMANDS, register_world_commands};

content::declare_reads!(
    /// What the host and the server read of the content, outside the shards (`map.inspect`, a scenario's or a
    /// server's characters and their items): the parts they need, from the host's current version at each use (`docs/plan/phase-3.md`, the
    /// policy table). The host keeps nothing derived from it, so it reconciles nothing.
    pub struct HostReads {
        MapGrid: ReadAtUse,
        MapAttributes: ReadAtUse,
        Portals: ReadAtUse,
        WorldSettings: ReadAtUse,
        BaseSpeed: ReadAtUse,
        ItemStats: ReadAtUse,
        ItemAttributes: ReadAtUse,
        Tattoos: ReadAtUse,
    }
);

use crate::host::Envelope;
use crate::hub::Admission;
use crate::runtime::Shared;
use control::{Caller, Dispatch, DispatchError, ShardAnswers};
use shard::CommandCaller;
use tokio::sync::oneshot;

impl Dispatch for Shared {
    fn every_shard<'a>(&'a self, name: &'a str, args: &'a str, caller: &'a Caller) -> ShardAnswers<'a> {
        Box::pin(async move {
            // The player's own shard runs it for the player, with the line's number (a channel move it asks for
            // waits for that line's answer); the front end checked its role for the others.
            let own = match caller {
                Caller::Player(player) => self
                    .hub
                    .shard_of(player.channel)
                    .map(|shard| (shard, player.session, player.line)),
                Caller::Operator => None,
            };
            // Every other shard runs a player's command on its behalf: for the operator, with its role (council R1-2).
            let others = match caller {
                Caller::Player(player) => CommandCaller::OnBehalf(player.role),
                Caller::Operator => CommandCaller::Operator,
            };
            // Sent to every shard first, then awaited: the shards run it side by side.
            let mut pending = Vec::with_capacity(self.hub.shards.len());
            for shard in 0..self.hub.shards.len() {
                let (caller, line) = match own {
                    Some((own, session, line)) if own == shard => (CommandCaller::Session(session), Some(line)),
                    _ => (others, None),
                };
                let (reply, answer) = oneshot::channel();
                let envelope = Envelope::Command {
                    name: name.into(),
                    args: args.into(),
                    caller,
                    line,
                    reply,
                };
                pending.push(match self.hub.send_admitted(shard, envelope) {
                    Ok(()) => Ok(answer),
                    Err(Admission::Full) => Err(DispatchError::Busy),
                    Err(Admission::Gone) => Err(DispatchError::Gone),
                });
            }
            let mut answers = Vec::with_capacity(pending.len());
            for answer in pending {
                answers.push(match answer {
                    Ok(answer) => answer.await.map_err(|_| DispatchError::Gone),
                    Err(error) => Err(error),
                });
            }
            answers
        })
    }
}
