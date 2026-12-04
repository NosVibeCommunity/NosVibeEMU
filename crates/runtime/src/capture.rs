//! Packet capture (`packets.capture`, `wait.packet`): the lines a session sent and was sent, as text, kept on its
//! shard thread in a bounded buffer with sequence numbers, so an agent reads them, or waits for one, without missing
//! any between two calls (`docs/spec/toolkit/commands.md`, "Packets").
//!
//! Only captured sessions cost anything: their output is read back from the packed bytes the shard flushed.

use game_api::header_of;
use proto::Codepage;
use proto::channel::ChannelDecoder;
use serde_json::{Value, json};
use std::collections::VecDeque;
use tokio::sync::oneshot;
use world::OUTPUT_LIMIT;

/// The most lines a capture keeps; older ones are dropped.
pub(crate) const CAPTURE_LINES: usize = 1024;

/// The most bytes of text a capture keeps; older lines are dropped.
pub(crate) const CAPTURE_BYTES: usize = 256 * 1024;

/// The most `wait.packet` calls waiting on one capture at once.
pub(crate) const CAPTURE_WAITERS: usize = 16;

/// Which way a line went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    /// From the client to the server.
    In,
    /// From the server to the client.
    Out,
}

/// One captured line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Captured {
    /// Its number in the capture, from 1.
    pub(crate) seq: u64,
    pub(crate) direction: Direction,
    pub(crate) line: Box<str>,
}

impl Captured {
    /// The line as an answer.
    pub(crate) fn to_json(&self) -> Value {
        let direction = match self.direction {
            Direction::In => "in",
            Direction::Out => "out",
        };
        json!({ "seq": self.seq, "direction": direction, "line": self.line })
    }
}

/// A `wait.packet` call: the first line sent to the client with this header after `after`.
#[derive(Debug)]
struct Waiter {
    header: Box<str>,
    after: u64,
    reply: oneshot::Sender<Captured>,
}

/// Why a waiter was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TooManyWaiters;

/// One session's capture.
#[derive(Debug)]
pub(crate) struct Capture {
    codepage: Codepage,
    /// Reads the packed output back into lines.
    decoder: ChannelDecoder,
    lines: VecDeque<Captured>,
    bytes: usize,
    /// The number of the last line captured (0: none yet).
    last: u64,
    waiters: Vec<Waiter>,
    text: String,
}

impl Capture {
    /// An empty capture of a client that reads `codepage`.
    pub(crate) fn new(codepage: Codepage) -> Self {
        Self {
            codepage,
            decoder: ChannelDecoder::from_server(OUTPUT_LIMIT),
            lines: VecDeque::new(),
            bytes: 0,
            last: 0,
            waiters: Vec::new(),
            text: String::new(),
        }
    }

    /// The number of the last line captured (0: none yet).
    pub(crate) const fn last(&self) -> u64 {
        self.last
    }

    /// The lines kept after `after`, oldest first.
    pub(crate) fn since(&self, after: u64) -> impl Iterator<Item = &Captured> {
        self.lines.iter().filter(move |line| line.seq > after)
    }

    /// Captures a line.
    pub(crate) fn record(&mut self, direction: Direction, line: &str) {
        self.last += 1;
        let captured = Captured {
            seq: self.last,
            direction,
            line: line.into(),
        };
        if direction == Direction::Out {
            self.wake(&captured);
        }
        self.bytes += captured.line.len();
        self.lines.push_back(captured);
        while self.lines.len() > CAPTURE_LINES || self.bytes > CAPTURE_BYTES {
            let Some(oldest) = self.lines.pop_front() else { break };
            self.bytes -= oldest.line.len();
        }
    }

    /// Captures one packet sent straight to the connection (an injected line, a command's answer), as the client reads
    /// it: `encoded` in the client's codepage, decoded back, so a character the codepage cannot carry shows as the
    /// client gets it.
    pub(crate) fn record_sent(&mut self, encoded: &[u8]) {
        let mut text = core::mem::take(&mut self.text);
        text.clear();
        self.codepage.decode_into(encoded, &mut text);
        self.record(Direction::Out, &text);
        self.text = text;
    }

    /// Captures what the server sent: packed server packets, as flushed to the connection.
    pub(crate) fn record_output(&mut self, bytes: &[u8]) {
        if self.decoder.feed(bytes).is_err() {
            // More than a step's output without a packet end: start over rather than keep it.
            self.decoder = ChannelDecoder::from_server(OUTPUT_LIMIT);
            return;
        }
        let mut text = core::mem::take(&mut self.text);
        while let Ok(Some(packet)) = self.decoder.next_packet() {
            text.clear();
            self.codepage.decode_into(packet, &mut text);
            self.record(Direction::Out, &text);
        }
        self.text = text;
    }

    /// Answers a waiter with the first line kept after `after` that matches it; else keeps it until one comes.
    ///
    /// # Errors
    /// [`TooManyWaiters`] when [`CAPTURE_WAITERS`] are waiting already.
    pub(crate) fn wait(
        &mut self,
        header: &str,
        after: u64,
        reply: oneshot::Sender<Captured>,
    ) -> Result<(), TooManyWaiters> {
        let found = self
            .since(after)
            .find(|line| line.direction == Direction::Out && header_of(&line.line) == header)
            .cloned();
        if let Some(found) = found {
            let _ = reply.send(found);
            return Ok(());
        }
        self.waiters.retain(|waiter| !waiter.reply.is_closed());
        if self.waiters.len() >= CAPTURE_WAITERS {
            return Err(TooManyWaiters);
        }
        self.waiters.push(Waiter {
            header: header.into(),
            after,
            reply,
        });
        Ok(())
    }

    fn wake(&mut self, line: &Captured) {
        let header = header_of(&line.line);
        let mut index = 0;
        while let Some(waiter) = self.waiters.get(index) {
            if waiter.reply.is_closed() {
                self.waiters.swap_remove(index);
            } else if line.seq > waiter.after && *waiter.header == *header {
                let waiter = self.waiters.swap_remove(index);
                let _ = waiter.reply.send(line.clone());
            } else {
                index += 1;
            }
        }
    }
}

// The capture is the host's own (not public): its rules are tested here.
#[cfg(test)]
mod tests {
    use super::*;
    use proto::channel::encode_server_packet;

    fn waiting(capture: &mut Capture, header: &str, after: u64) -> oneshot::Receiver<Captured> {
        let (reply, answer) = oneshot::channel();
        capture.wait(header, after, reply).unwrap();
        answer
    }

    #[test]
    fn lines_are_numbered_and_only_the_newest_are_kept() {
        let mut capture = Capture::new(Codepage::Windows1252);
        assert_eq!(capture.last(), 0);
        for n in 0..CAPTURE_LINES + 10 {
            capture.record(Direction::In, &format!("walk {n}"));
        }
        assert_eq!(capture.last(), (CAPTURE_LINES + 10) as u64);
        let kept: Vec<u64> = capture.since(0).map(|line| line.seq).collect();
        assert_eq!(kept.len(), CAPTURE_LINES);
        assert_eq!(kept.first(), Some(&11));
        assert_eq!(capture.since(capture.last() - 2).count(), 2);
    }

    #[test]
    fn a_capture_holds_a_bounded_number_of_bytes() {
        let mut capture = Capture::new(Codepage::Windows1252);
        let line = "x".repeat(100 * 1024);
        for _ in 0..4 {
            capture.record(Direction::Out, &line);
        }
        // Two lines fit in 256 KiB, three do not.
        assert_eq!(capture.since(0).map(|line| line.seq).collect::<Vec<_>>(), [3, 4]);
    }

    #[test]
    fn a_wait_takes_a_line_already_kept_after_its_number() {
        let mut capture = Capture::new(Codepage::Windows1252);
        capture.record(Direction::Out, "at 1 2 3");
        capture.record(Direction::In, "tp 1");
        capture.record(Direction::Out, "tp 1 1 2 0");
        let mut answer = waiting(&mut capture, "tp", 0);
        // The line the client sent with that header does not count.
        assert_eq!(answer.try_recv().unwrap().seq, 3);
        // After the line: nothing yet.
        let mut answer = waiting(&mut capture, "tp", 3);
        assert!(answer.try_recv().is_err());
        capture.record(Direction::Out, "tpx 1");
        assert!(answer.try_recv().is_err());
        capture.record(Direction::Out, "tp 1 5 6 0");
        let line = answer.try_recv().unwrap();
        assert_eq!((line.seq, &*line.line), (5, "tp 1 5 6 0"));
    }

    #[test]
    fn waits_are_bounded_and_a_dropped_one_frees_its_place() {
        let mut capture = Capture::new(Codepage::Windows1252);
        let mut held: Vec<_> = (0..CAPTURE_WAITERS).map(|_| waiting(&mut capture, "x", 0)).collect();
        let (reply, _answer) = oneshot::channel();
        assert_eq!(capture.wait("x", 0, reply), Err(TooManyWaiters));
        held.pop();
        let (reply, _answer) = oneshot::channel();
        assert_eq!(capture.wait("x", 0, reply), Ok(()));
    }

    #[test]
    fn output_is_read_back_from_the_packed_bytes_also_across_flushes() {
        let mut capture = Capture::new(Codepage::Windows1252);
        let mut bytes = Vec::new();
        encode_server_packet(b"say 1 2 12 h\xe9llo", &mut bytes);
        encode_server_packet(b"tp 1 1 5 6 0", &mut bytes);
        let (first, second) = bytes.split_at(bytes.len() - 3);
        capture.record_output(first);
        capture.record_output(second);
        let lines: Vec<&str> = capture.since(0).map(|line| &*line.line).collect();
        assert_eq!(lines, ["say 1 2 12 héllo", "tp 1 1 5 6 0"]);
        assert!(capture.since(0).all(|line| line.direction == Direction::Out));
    }
}
