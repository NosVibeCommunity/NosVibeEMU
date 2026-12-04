//! The ends of map joins, marked for a scenario's client (`packets.mark_joins`, development only;
//! `docs/spec/toolkit/scenarios.md` §2): after the output of each step that joined the session to a map (a step whose
//! output to it holds a `c_info`), the host writes [`JOIN_END`], so a reader knows where each join ends even when
//! several are queued. The simulator puts the same line at the same place (`testkit::sim::Simulator::mark_join_ends`).
//!
//! Only marked sessions cost anything: their output is read back from the packed bytes the shard flushed, as a
//! capture's is.

use proto::channel::ChannelDecoder;
use world::OUTPUT_LIMIT;

/// The line that follows a map join in a marked session's stream. No packet has this header; a client of the
/// scenario runner takes it out before a script sees anything.
pub const JOIN_END: &str = "scenario_join_end";

/// The header that starts a map join (`docs/spec/world/entry.md` §2).
const JOIN_START: &[u8] = b"c_info";

/// A marked session's reading of its own output.
#[derive(Debug)]
pub(crate) struct JoinWatch {
    decoder: ChannelDecoder,
}

impl JoinWatch {
    pub(crate) fn new() -> Self {
        Self {
            decoder: ChannelDecoder::from_server(OUTPUT_LIMIT),
        }
    }

    /// Reads one step's flushed output: whether it holds the start of a map join.
    pub(crate) fn joins(&mut self, bytes: &[u8]) -> bool {
        if self.decoder.feed(bytes).is_err() {
            // More than a step's output without a packet end: start over rather than keep it.
            self.decoder = ChannelDecoder::from_server(OUTPUT_LIMIT);
            return false;
        }
        let mut joined = false;
        while let Ok(Some(packet)) = self.decoder.next_packet() {
            // The header is ASCII in every codepage: the bytes up to the first space.
            joined |= packet.split(|&byte| byte == b' ').next() == Some(JOIN_START);
        }
        joined
    }
}
