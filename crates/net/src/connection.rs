//! The two kinds of connection: the login connection and the channel connection.
//!
//! Each owns the read half of its socket, the frame decoder of its kind and a handle to its output queue (whose writer
//! task owns the write half). Reading returns the next packet as text borrowed from the decoder (or, for text that is
//! not plain ASCII, from a scratch buffer of the connection), so nothing is copied or allocated per packet once the
//! buffers are warm. Sending encodes into buffers the connection keeps and appends to the output queue.
//!
//! Every read is bounded by a deadline the caller gives, and ends early when the shutdown starts or the output fails
//! (the peer stopped reading, or is gone). An output that failed wins over input: no packet is handed out after it,
//! buffered or not.

use crate::listener::Held;
use crate::outbox::{AbortOnDrop, Closed, Outbox, OutputEnd};
use crate::race::{Either, race};
use crate::shutdown::ShutdownSignal;
use proto::channel::{ChannelDecoder, SessionKey};
use proto::login::{LoginDecoder, encrypt_server_packet};
use proto::{Codepage, FrameError, Packet, Region};
use std::io;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::tcp::OwnedReadHalf;
use tokio::time::Instant;

/// Why no packet was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecvError {
    /// The peer closed the connection.
    Closed,
    /// No whole packet arrived before the deadline.
    TimedOut,
    /// The server is shutting down.
    Shutdown,
    /// The bytes cannot be cut into packets (a packet longer than the limit).
    Frame(FrameError),
    /// Reading from the socket failed.
    Io(io::ErrorKind),
    /// The output queue ended (the peer did not read fast enough, or writing failed), so the connection is over.
    OutputEnded(OutputEnd),
    /// A channel packet does not start with a packet number (protocol §3.3).
    NoPacketNumber,
    /// The peer filled the frame limit during a wait that does not take that much ([`WhenFull::End`]).
    Flooded,
}

impl std::fmt::Display for RecvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closed => f.write_str("the peer closed the connection"),
            Self::TimedOut => f.write_str("no packet before the deadline"),
            Self::Shutdown => f.write_str("the server is shutting down"),
            Self::Frame(e) => e.fmt(f),
            Self::Io(kind) => write!(f, "reading failed: {kind}"),
            Self::OutputEnded(end) => write!(f, "the output ended: {end:?}"),
            Self::NoPacketNumber => f.write_str("a channel packet without a packet number"),
            Self::Flooded => f.write_str("the peer filled the frame limit during a wait"),
        }
    }
}

impl std::error::Error for RecvError {}

impl From<FrameError> for RecvError {
    fn from(e: FrameError) -> Self {
        Self::Frame(e)
    }
}

/// What [`ChannelConnection::wait_for`] does when what the peer sends meanwhile fills the frame limit: the connection
/// can only notice the peer's end by reading, and nothing more is read until the buffered packets are taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhenFull {
    /// Reading pauses until the work is done; the peer's end is noticed after it. For waits a client may legitimately
    /// send through (the character screen's queries), whose work does not outlast the peer in a way that matters.
    Pause,
    /// The wait ends with [`RecvError::Flooded`]. For waits the peer has no business sending that much through (a
    /// handshake before its answer), where the work must not finish for a peer that may have left.
    End,
}

/// Limits of every connection of a listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionSettings {
    /// The most bytes of one packet the decoder buffers (`proto`'s default is the client's 8 KiB send buffer).
    pub frame_limit: usize,
    /// The most bytes queued for the peer and not yet written; more disconnects it (a slow reader).
    pub output_limit: usize,
    /// The longest one write to the socket may take; longer disconnects the peer.
    pub write_timeout: Duration,
}

impl Default for ConnectionSettings {
    fn default() -> Self {
        Self {
            frame_limit: proto::channel::DEFAULT_LIMIT,
            output_limit: 256 * 1024,
            write_timeout: Duration::from_secs(10),
        }
    }
}

/// What both kinds of connection share: the socket's read half, the output queue and the bookkeeping that ends with
/// the connection.
#[derive(Debug)]
struct Link {
    peer: SocketAddr,
    /// When the listener accepted the connection.
    accepted_at: Instant,
    reader: OwnedReadHalf,
    outbox: AbortOnDrop,
    shutdown: ShutdownSignal,
    write_timeout: Duration,
    /// Counts the connection for the shutdown and for its address's limit until it is dropped.
    _held: Held,
}

impl Link {
    /// Reads what arrived into `buf`, waiting until `deadline` at most.
    async fn read_into(&mut self, buf: &mut [u8], deadline: Instant) -> Result<usize, RecvError> {
        if self.shutdown.is_started() {
            return Err(RecvError::Shutdown);
        }
        let Self {
            peer,
            reader,
            outbox,
            shutdown,
            ..
        } = self;
        let read = tokio::time::timeout_at(deadline, reader.read(buf));
        let stop = race(shutdown.started(), outbox.0.ended());
        // The stop first: when the output ended and bytes are ready at once, the connection ends.
        match race(stop, read).await {
            Either::Right(Ok(Ok(0))) => {
                tracing::trace!(target: "wire", peer = %peer, "read: the client closed the connection");
                Err(RecvError::Closed)
            }
            Either::Right(Ok(Ok(n))) => {
                // The count only: the ciphers are fixed or have 256 keys, so raw bytes would give away the secrets
                // the text log hides.
                tracing::trace!(target: "wire", peer = %peer, bytes = n, "read");
                Ok(n)
            }
            Either::Right(Ok(Err(e))) => Err(RecvError::Io(e.kind())),
            Either::Right(Err(_)) => Err(RecvError::TimedOut),
            Either::Left(Either::Left(())) => Err(RecvError::Shutdown),
            Either::Left(Either::Right(end)) => Err(RecvError::OutputEnded(end)),
        }
    }

    /// Waits for `work` until `deadline` at most, ending early when the shutdown starts or the output ends; reads
    /// nothing.
    async fn wait<F: Future>(&mut self, work: F, deadline: Instant) -> Result<F::Output, RecvError> {
        if self.shutdown.is_started() {
            return Err(RecvError::Shutdown);
        }
        let Self { outbox, shutdown, .. } = self;
        let stop = race(shutdown.started(), outbox.0.ended());
        match race(tokio::time::timeout_at(deadline, work), stop).await {
            Either::Left(Ok(output)) => Ok(output),
            Either::Left(Err(_)) => Err(RecvError::TimedOut),
            Either::Right(Either::Left(())) => Err(RecvError::Shutdown),
            Either::Right(Either::Right(end)) => Err(RecvError::OutputEnded(end)),
        }
    }

    /// [`RecvError::OutputEnded`] once the output was aborted (an overflow) or ended: checked before every packet is
    /// handed out, so packets buffered or ready on the socket never keep a connection alive whose output is gone.
    fn output_open(&self) -> Result<(), RecvError> {
        self.outbox
            .0
            .end()
            .map_or(Ok(()), |end| Err(RecvError::OutputEnded(end)))
    }

    /// Sends what is queued, closes the sending side and waits for it (at most the write timeout).
    async fn finish(self) {
        let outbox = &self.outbox.0;
        outbox.close();
        let _ = tokio::time::timeout(self.write_timeout, outbox.ended()).await;
    }
}

/// Buffers to encode outgoing packets into, kept by the connection.
#[derive(Debug, Default)]
struct Encoding {
    text: String,
    bytes: Vec<u8>,
}

impl Encoding {
    /// Writes `packet` as codepage bytes into `self.bytes`.
    fn encode<'p, P: Packet<'p>>(&mut self, packet: &P, codepage: Codepage) -> &[u8] {
        self.text.clear();
        proto::encode_into(packet, &mut self.text);
        self.bytes.clear();
        codepage.encode_into(&self.text, &mut self.bytes);
        &self.bytes
    }
}

/// A connection to the login port: the client sends one packet (`NoS0575` or `NoS0577`) and gets one answer.
#[derive(Debug)]
pub struct LoginConnection {
    link: Link,
    decoder: LoginDecoder,
    /// The login text's codepage: the client's region is not known yet, and the reference server reads it as
    /// English text (protocol §7, open question 1).
    codepage: Codepage,
    scratch: String,
    encoding: Encoding,
}

impl LoginConnection {
    pub(crate) fn new(
        peer: SocketAddr,
        reader: OwnedReadHalf,
        outbox: Outbox,
        shutdown: ShutdownSignal,
        settings: &ConnectionSettings,
        held: Held,
    ) -> Self {
        Self {
            link: Link {
                peer,
                accepted_at: Instant::now(),
                reader,
                outbox: AbortOnDrop(outbox),
                shutdown,
                write_timeout: settings.write_timeout,
                _held: held,
            },
            decoder: LoginDecoder::from_client(settings.frame_limit),
            codepage: Region::English.codepage(),
            scratch: String::new(),
            encoding: Encoding::default(),
        }
    }

    /// The peer's address.
    #[must_use]
    pub fn peer(&self) -> SocketAddr {
        self.link.peer
    }

    /// When the listener accepted the connection: the start of its login or handshake deadline.
    #[must_use]
    pub fn accepted_at(&self) -> Instant {
        self.link.accepted_at
    }

    /// The next packet, as text, waiting until `deadline` at most.
    ///
    /// # Errors
    /// [`RecvError`] when the connection is over: the caller closes it.
    pub async fn recv(&mut self, deadline: Instant) -> Result<&str, RecvError> {
        loop {
            self.link.output_open()?;
            if self.decoder.has_packet()? {
                break;
            }
            let n = self.link.read_into(self.decoder.read_buf(), deadline).await?;
            self.decoder.filled(n);
        }
        let bytes = self.decoder.next_packet()?.ok_or(RecvError::Closed)?;
        Ok(self.codepage.decode(bytes, &mut self.scratch))
    }

    /// Queues `packet` for the client.
    ///
    /// # Errors
    /// [`Closed`] when the output is closed or overflows.
    pub fn send<'p, P: Packet<'p>>(&mut self, packet: &P) -> Result<(), Closed> {
        let bytes = self.encoding.encode(packet, self.codepage);
        // The header only: the server list carries the session key.
        tracing::trace!(target: "wire", peer = %self.link.peer, header = P::HEADER, bytes = bytes.len(), "send");
        self.link
            .outbox
            .0
            .push_with(bytes.len() + 1, |queue| encrypt_server_packet(bytes, queue))
    }

    /// Sends what is queued and closes the connection.
    pub async fn finish(self) {
        self.link.finish().await;
    }
}

/// A packet the client sent on a channel: its packet number and the text after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientPacket<'a> {
    /// The client's packet number (protocol §3.3).
    pub number: u16,
    /// The packet after its number: a header and fields, or a header-less handshake line.
    pub text: &'a str,
}

impl ClientPacket<'_> {
    /// Whether this is the client's keep-alive (`"<number> 0"`, every 10 seconds), which the server ignores.
    #[must_use]
    pub fn is_keepalive(&self) -> bool {
        self.text == KEEPALIVE
    }
}

/// The text of the client's keep-alive packet.
const KEEPALIVE: &str = "0";

/// A connection to a channel port, for the whole session: the handshake, the character screen, then the world.
#[derive(Debug)]
pub struct ChannelConnection {
    link: Link,
    decoder: ChannelDecoder,
    codepage: Codepage,
    scratch: String,
    encoding: Encoding,
    /// The number of the last packet read, to notice gaps.
    last_number: Option<u16>,
    /// Whether the wire log shows the text of what the client sends, and which lines it must not show: `None` during
    /// the handshake, whose lines are the session key, the account and the password
    /// ([`ChannelConnection::log_text`]).
    log_text: Option<fn(&str) -> bool>,
}

impl ChannelConnection {
    pub(crate) fn new(
        peer: SocketAddr,
        reader: OwnedReadHalf,
        outbox: Outbox,
        shutdown: ShutdownSignal,
        settings: &ConnectionSettings,
        held: Held,
    ) -> Self {
        Self {
            link: Link {
                peer,
                accepted_at: Instant::now(),
                reader,
                outbox: AbortOnDrop(outbox),
                shutdown,
                write_timeout: settings.write_timeout,
                _held: held,
            },
            decoder: ChannelDecoder::from_client(settings.frame_limit),
            codepage: Region::English.codepage(),
            scratch: String::new(),
            encoding: Encoding::default(),
            last_number: None,
            log_text: None,
        }
    }

    /// Lets the wire log show the text of the client's packets from now on, except the lines whose header `secret`
    /// accepts (only their header and length); called once the handshake, which carries the password, is over.
    pub fn log_text(&mut self, secret: fn(&str) -> bool) {
        self.log_text = Some(secret);
    }

    /// The peer's address.
    #[must_use]
    pub fn peer(&self) -> SocketAddr {
        self.link.peer
    }

    /// When the listener accepted the connection: the start of its login or handshake deadline.
    #[must_use]
    pub fn accepted_at(&self) -> Instant {
        self.link.accepted_at
    }

    /// Decrypts every packet after the one just read with `key` (the handshake's first line carries it).
    pub fn set_session_key(&mut self, key: SessionKey) {
        self.decoder.set_session_key(key);
    }

    /// Reads and writes text in the codepage of `region` from now on.
    pub fn set_region(&mut self, region: Region) {
        self.codepage = region.codepage();
    }

    /// A handle to the output queue, for whoever sends to this client besides the connection (the world).
    #[must_use]
    pub fn outbox(&self) -> Outbox {
        self.link.outbox.0.clone()
    }

    /// The next packet, waiting until `deadline` at most. Keep-alive packets are returned too
    /// ([`ClientPacket::is_keepalive`]).
    ///
    /// # Errors
    /// [`RecvError`] when the connection is over: the caller closes it. [`RecvError::NoPacketNumber`] when the packet
    /// does not start with a number, which the reference server also answers by closing the connection.
    pub async fn recv(&mut self, deadline: Instant) -> Result<ClientPacket<'_>, RecvError> {
        loop {
            self.link.output_open()?;
            if self.decoder.has_packet()? {
                break;
            }
            let n = self.link.read_into(self.decoder.read_buf(), deadline).await?;
            self.decoder.filled(n);
        }
        let bytes = self.decoder.next_packet()?.ok_or(RecvError::Closed)?;
        let line = self.codepage.decode(bytes, &mut self.scratch);
        let (number, text) = line.split_once(' ').unwrap_or((line, ""));
        let number: u16 = number.parse().map_err(|_| RecvError::NoPacketNumber)?;
        if let Some(last) = self.last_number {
            // The client never sends 65535: after 65534 comes 0 (protocol §3.3).
            let expected = if last >= u16::MAX - 1 { 0 } else { last + 1 };
            if number != expected {
                tracing::debug!(peer = %self.link.peer, expected, number, "packet number out of sequence");
            }
        }
        self.last_number = Some(number);
        if tracing::enabled!(target: "wire", tracing::Level::TRACE) {
            let header = line_header(text);
            match self.log_text {
                Some(secret) if !secret(header) => {
                    tracing::trace!(target: "wire", peer = %self.link.peer, number, text, "recv");
                }
                Some(_) => tracing::trace!(target: "wire", peer = %self.link.peer, number, header, bytes = text.len(),
                    "recv (secret not shown)"),
                None => tracing::trace!(target: "wire", peer = %self.link.peer, number, bytes = text.len(),
                    "recv (handshake)"),
            }
        }
        Ok(ClientPacket { number, text })
    }

    /// Runs `work` (a query, a password check) while the connection is still read, until `deadline` at most.
    ///
    /// What arrives meanwhile is kept for [`ChannelConnection::recv`], packets included, up to the frame limit; then
    /// `when_full` decides: reading pauses until the work is done ([`WhenFull::Pause`]), or the wait ends
    /// ([`WhenFull::End`]). The wait ends early, dropping `work`, when the peer closes the connection or reading fails,
    /// when the shutdown starts or the output ends: a peer that left is noticed at once, not when the work finally
    /// answers (with [`WhenFull::Pause`], only while the frame limit is not full). When the work and the end are ready
    /// together, the work wins.
    ///
    /// # Errors
    /// [`RecvError`] when the connection is over ([`RecvError::TimedOut`] when `deadline` passed first,
    /// [`RecvError::Flooded`] when the frame limit filled with [`WhenFull::End`]): the caller closes it.
    pub async fn wait_for<F: Future>(
        &mut self,
        deadline: Instant,
        when_full: WhenFull,
        work: F,
    ) -> Result<F::Output, RecvError> {
        let mut work = std::pin::pin!(work);
        loop {
            self.link.output_open()?;
            let buf = self.decoder.read_buf();
            if buf.is_empty() {
                // What arrived fills the limit: nothing more is read until the packets are taken, so the peer's end
                // cannot be noticed meanwhile.
                return match when_full {
                    WhenFull::Pause => self.link.wait(work, deadline).await,
                    WhenFull::End => Err(RecvError::Flooded),
                };
            }
            match race(work.as_mut(), self.link.read_into(buf, deadline)).await {
                Either::Left(output) => return Ok(output),
                Either::Right(n) => self.decoder.filled(n?),
            }
        }
    }

    /// Queues `packet` for the client.
    ///
    /// # Errors
    /// [`Closed`] when the output is closed or overflows.
    pub fn send<'p, P: Packet<'p>>(&mut self, packet: &P) -> Result<(), Closed> {
        let bytes = self.encoding.encode(packet, self.codepage);
        self.link.outbox.0.push_channel_packet(bytes)
    }

    /// Sends what is queued and closes the connection.
    pub async fn finish(self) {
        self.link.finish().await;
    }
}

/// The header of a client line as the handlers read it (separators `' '` and `'^'`, leading ones skipped), so a line
/// the lobby takes for a secret one is never shown whole in the wire log.
fn line_header(text: &str) -> &str {
    proto::Reader::channel_line(text).next_token().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::line_header;

    #[test]
    fn the_logged_header_is_the_one_the_handlers_read() {
        for line in [
            "Char_DEL 0 secret",
            "Char_DEL^0^secret",
            " Char_DEL 0 secret",
            "^Char_DEL 0 secret",
        ] {
            assert_eq!(line_header(line), "Char_DEL", "{line:?}");
        }
        assert_eq!(line_header(""), "");
    }
}
