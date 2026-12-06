//! The headless client: the login and channel sides of the game client, over real TCP, built on `proto` and
//! `packets` alone.
//!
//! It sends what the client sends (the login packet; the three handshake lines in one write; numbered, encrypted
//! packets) and reads what the server answers as text, so a test checks the lines the client would get. In the world
//! it enters with `game_start` ([`ChannelClient::enter_world`]), walks, says and takes portals with the real packets
//! of `packets`, waits for a packet by its header with a deadline ([`ChannelClient::wait_for`]) and reads it into a
//! typed value ([`decode`]).

use packets::chat::{ChatText, Say};
use packets::login::{LauncherLogin, LoginRefusal, LoginRefused, PasswordLogin, ServerList};
use packets::movement::{TakePortal, Walk};
use persistence::ClientPasswordDigest;
use proto::channel::{ChannelDecoder, ClientEncoder, SessionKey};
use proto::login::{LoginDecoder, encrypt_client_packet};
use proto::{Codepage, DecodeError, FrameError, Packet, Region, Rest, decode_line, encode_into};
use std::fmt;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpSocket, TcpStream};
use tokio::time::timeout;

/// How long the client waits for an answer by default.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

/// What went wrong on the client's side.
#[derive(Debug)]
pub enum ClientError {
    /// The socket failed.
    Io(io::ErrorKind),
    /// The server's bytes cannot be cut into packets.
    Frame(FrameError),
    /// A packet of the server does not decode.
    Decode(DecodeError),
    /// No answer before the timeout.
    TimedOut,
    /// The server closed the connection.
    Closed,
    /// The server answered something else than expected; the line is given.
    Unexpected(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(kind) => write!(f, "socket error: {kind}"),
            Self::Frame(error) => write!(f, "framing error: {error:?}"),
            Self::Decode(error) => write!(f, "decode error: {error:?}"),
            Self::TimedOut => f.write_str("no answer in time"),
            Self::Closed => f.write_str("the server closed the connection"),
            Self::Unexpected(line) => write!(f, "unexpected answer: {line}"),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<io::Error> for ClientError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.kind())
    }
}

impl From<FrameError> for ClientError {
    fn from(error: FrameError) -> Self {
        Self::Frame(error)
    }
}

impl From<DecodeError> for ClientError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

/// The hexadecimal SHA-512 of a password, as the client sends it in `NoS0575`.
#[must_use]
pub fn password_hash(password: &str) -> String {
    let digest = ClientPasswordDigest::from_password(password);
    let mut hex = String::with_capacity(ClientPasswordDigest::LEN * 2);
    for byte in digest.as_bytes() {
        hex.push(char::from(HEX[usize::from(byte >> 4)]));
        hex.push(char::from(HEX[usize::from(byte & 0x0F)]));
    }
    hex
}

/// Hexadecimal of a text's bytes, as the client sends the launcher code in `NoS0577`.
#[must_use]
pub fn hex_of(text: &str) -> String {
    let mut hex = String::with_capacity(text.len() * 2);
    for byte in text.bytes() {
        hex.push(char::from(HEX[usize::from(byte >> 4)]));
        hex.push(char::from(HEX[usize::from(byte & 0x0F)]));
    }
    hex
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// A `NoS0575` line in the client's layout (client notes, the send templates of the password login):
/// `NoS0575 <number> <name> <password hash> NONE <random hex> <region> <version> 0 <client hash>` with `version`, or
/// the client's short layout `NoS0575 <number> <name> <password hash> NONE <random hex>` without one.
#[must_use]
pub fn password_login(name: &str, password: &str, version: Option<&str>) -> String {
    let data = match version {
        Some(version) => format!("0039E3DC 0 {version} 0 C7D2503BB2D5A3EBD52A5C8D4A2BCE3F"),
        None => "0039E3DC".to_owned(),
    };
    let packet = PasswordLogin {
        session_number: 4_747_434,
        name,
        password_hash: &password_hash(password),
        installation_id: "NONE",
        client_data: Some(Rest(&data)),
    };
    let mut line = String::new();
    encode_into(&packet, &mut line);
    line
}

/// A `NoS0577` line: a launcher code, the client's region and version (`<region>\v<version>`).
#[must_use]
pub fn launcher_login(code: &str, region: Region, version: &str) -> String {
    let version_field = format!("{}\u{b}{version}", region.number());
    let packet = LauncherLogin {
        token_hex: &hex_of(code),
        installation_id: Some("9e2b8a4b-9b8f-4c5c-a5b6-3a2f6f6f3a1c"),
        random_hex: Some("003662BF"),
        client_version: Some(&version_field),
        client_language: Some("0"),
        client_hash: Some("C7D2503BB2D5A3EBD52A5C8D4A2BCE3F"),
    };
    let mut line = String::new();
    encode_into(&packet, &mut line);
    line
}

/// One channel of a server list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedChannel {
    /// Its address and port.
    pub addr: String,
    /// Its port.
    pub port: u16,
    /// Its load, `0..=20`.
    pub load: u8,
    /// Its number.
    pub channel: u8,
    /// The server's name as sent (`^` for spaces).
    pub server_name: String,
}

/// The server list of a successful login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Granted {
    /// The whole line, as the client got it.
    pub line: String,
    /// The region sent back.
    pub region: Region,
    /// The account name sent back.
    pub account: String,
    /// The session key for the channel handshake.
    pub key: SessionKey,
    /// The channels.
    pub channels: Vec<ListedChannel>,
}

/// The login server's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginAnswer {
    /// The server list.
    Granted(Granted),
    /// `failc` with this reason.
    Refused(LoginRefusal),
    /// The server closed the connection without an answer.
    Nothing,
}

impl LoginAnswer {
    /// The server list, or the answer as an error.
    ///
    /// # Errors
    /// [`ClientError::Unexpected`] for any other answer.
    pub fn granted(self) -> Result<Granted, ClientError> {
        match self {
            Self::Granted(granted) => Ok(granted),
            other => Err(ClientError::Unexpected(format!("{other:?}"))),
        }
    }
}

/// Connects to `addr`, from the local address `source` when one is given (the fight swarm gives each bot its own
/// loopback address, so the server's limits per address count each bot apart: `docs/spec/toolkit/swarm.md`).
///
/// # Errors
/// [`ClientError::Io`] when the socket cannot be bound or connected.
pub async fn connect_tcp(addr: SocketAddr, source: Option<IpAddr>) -> Result<TcpStream, ClientError> {
    let Some(source) = source else {
        return Ok(TcpStream::connect(addr).await?);
    };
    let socket = match source {
        IpAddr::V4(_) => TcpSocket::new_v4()?,
        IpAddr::V6(_) => TcpSocket::new_v6()?,
    };
    socket.bind(SocketAddr::new(source, 0))?;
    Ok(socket.connect(addr).await?)
}

/// Sends one login line to `login` and reads the answer until the server closes the connection.
///
/// # Errors
/// [`ClientError`] when the connection fails or the answer cannot be read.
pub async fn login(login: SocketAddr, line: &str) -> Result<LoginAnswer, ClientError> {
    login_from(login, line, None).await
}

/// As [`login`], from the local address `source` when one is given ([`connect_tcp`]).
///
/// # Errors
/// As [`login`].
pub async fn login_from(login: SocketAddr, line: &str, source: Option<IpAddr>) -> Result<LoginAnswer, ClientError> {
    let mut stream = connect_tcp(login, source).await?;
    let mut bytes = Vec::new();
    let mut encoded = Vec::new();
    Codepage::Windows1252.encode_into(line, &mut encoded);
    encrypt_client_packet(&encoded, &mut bytes);
    stream.write_all(&bytes).await?;

    let mut received = Vec::new();
    timeout(ANSWER_TIMEOUT, stream.read_to_end(&mut received))
        .await
        .map_err(|_| ClientError::TimedOut)??;
    let mut decoder = LoginDecoder::from_server(proto::login::DEFAULT_LIMIT);
    decoder.feed(&received)?;
    let Some(packet) = decoder.next_packet()? else {
        return Ok(LoginAnswer::Nothing);
    };
    let mut text = String::new();
    Codepage::Windows1252.decode_into(packet, &mut text);
    let header = proto::Reader::line(&text).next_token().unwrap_or("");
    if header == LoginRefused::HEADER {
        let refused = decode_line::<LoginRefused>(&text)?;
        return Ok(LoginAnswer::Refused(refused.reason));
    }
    if header != ServerList::HEADER {
        return Err(ClientError::Unexpected(text));
    }
    let list = decode_line::<ServerList<'_>>(&text)?;
    let channels = list
        .channels
        .0
        .iter()
        .map(|entry| ListedChannel {
            addr: entry.address.to_owned(),
            port: entry.port,
            load: entry.load,
            channel: entry.location.channel.get(),
            server_name: entry.location.server_name.0.to_owned(),
        })
        .collect();
    let granted = Granted {
        region: list.region,
        account: list.account.to_owned(),
        key: list.session_key,
        channels,
        line: text.clone(),
    };
    Ok(LoginAnswer::Granted(granted))
}

/// A connection to a channel after its handshake was sent.
#[derive(Debug)]
pub struct ChannelClient {
    stream: TcpStream,
    encoder: ClientEncoder,
    decoder: ChannelDecoder,
    codepage: Codepage,
    out: Vec<u8>,
}

impl ChannelClient {
    /// Connects to a channel and sends the three handshake lines in one write, as the client does: the session key,
    /// the account name, the password (or the launcher's placeholder).
    ///
    /// # Errors
    /// [`ClientError::Io`] when the connection fails.
    pub async fn connect(
        addr: SocketAddr,
        key: SessionKey,
        account: &str,
        password: &str,
        region: Region,
    ) -> Result<Self, ClientError> {
        Self::connect_with_lines(addr, &key.get().to_string(), key, &[account, password], region).await
    }

    /// Connects and sends `first` as the session line (encrypted with the handshake stage), then `lines` under
    /// `key`, in one write.
    ///
    /// # Errors
    /// [`ClientError::Io`] when the connection fails.
    pub async fn connect_with_lines(
        addr: SocketAddr,
        first: &str,
        key: SessionKey,
        lines: &[&str],
        region: Region,
    ) -> Result<Self, ClientError> {
        Self::connect_from(addr, None, first, key, lines, region).await
    }

    /// As [`connect_with_lines`](Self::connect_with_lines), from the local address `source` when one is given
    /// ([`connect_tcp`]).
    ///
    /// # Errors
    /// [`ClientError::Io`] when the connection fails.
    pub async fn connect_from(
        addr: SocketAddr,
        source: Option<IpAddr>,
        first: &str,
        key: SessionKey,
        lines: &[&str],
        region: Region,
    ) -> Result<Self, ClientError> {
        let stream = connect_tcp(addr, source).await?;
        let codepage = region.codepage();
        let mut client = Self {
            stream,
            encoder: ClientEncoder::new(codepage, 51_234),
            decoder: ChannelDecoder::from_server(proto::channel::DEFAULT_LIMIT),
            codepage,
            out: Vec::new(),
        };
        client.encoder.encode(first, &mut client.out);
        client.encoder.set_session_key(key);
        for line in lines {
            client.encoder.encode(line, &mut client.out);
        }
        client.flush().await?;
        Ok(client)
    }

    async fn flush(&mut self) -> Result<(), ClientError> {
        self.stream.write_all(&self.out).await?;
        self.out.clear();
        Ok(())
    }

    /// Sends one packet.
    ///
    /// # Errors
    /// [`ClientError::Io`] when writing fails.
    pub async fn send(&mut self, text: &str) -> Result<(), ClientError> {
        self.encoder.encode(text, &mut self.out);
        self.flush().await
    }

    /// Sends several packets in one write (a burst the server reads at once).
    ///
    /// # Errors
    /// [`ClientError::Io`] when writing fails.
    pub async fn send_all(&mut self, lines: &[&str]) -> Result<(), ClientError> {
        for line in lines {
            self.encoder.encode(line, &mut self.out);
        }
        self.flush().await
    }

    /// The next line of the server, waiting up to `wait`. [`ClientError::Closed`] when the server closed the
    /// connection.
    ///
    /// # Errors
    /// [`ClientError`] when nothing comes or the bytes cannot be read.
    pub async fn recv_within(&mut self, wait: Duration) -> Result<String, ClientError> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            if self.decoder.has_packet()? {
                let mut text = String::new();
                if let Some(packet) = self.decoder.next_packet()? {
                    self.codepage.decode_into(packet, &mut text);
                }
                return Ok(text);
            }
            let read = tokio::time::timeout_at(deadline, self.stream.read(self.decoder.read_buf()))
                .await
                .map_err(|_| ClientError::TimedOut)?;
            match read {
                Ok(0) => return Err(ClientError::Closed),
                Ok(n) => self.decoder.filled(n),
                Err(error) if error.kind() == io::ErrorKind::ConnectionReset => return Err(ClientError::Closed),
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// The next line of the server, within [`ANSWER_TIMEOUT`].
    ///
    /// # Errors
    /// As [`recv_within`](Self::recv_within).
    pub async fn recv(&mut self) -> Result<String, ClientError> {
        self.recv_within(ANSWER_TIMEOUT).await
    }

    /// Reads a whole character list (`clist_start` … `clist_end`) and returns its `clist` lines.
    ///
    /// # Errors
    /// [`ClientError::Unexpected`] when another line comes first.
    pub async fn character_list(&mut self) -> Result<Vec<String>, ClientError> {
        let first = self.recv().await?;
        if first != "clist_start 0" {
            return Err(ClientError::Unexpected(first));
        }
        let mut entries = Vec::new();
        loop {
            let line = self.recv().await?;
            if line == "clist_end" {
                return Ok(entries);
            }
            if !line.starts_with("clist ") {
                return Err(ClientError::Unexpected(line));
            }
            entries.push(line);
        }
    }

    /// Waits until the server closes the connection, reading and dropping what it sends; `false` when it is still
    /// open after `wait`.
    pub async fn closed_within(&mut self, wait: Duration) -> bool {
        loop {
            match self.recv_within(wait).await {
                Ok(_) => {}
                Err(ClientError::TimedOut) => return false,
                Err(_) => return true,
            }
        }
    }

    /// Sends a packet of `packets`.
    ///
    /// # Errors
    /// [`ClientError::Io`] when writing fails.
    pub async fn send_packet<'p, P: Packet<'p>>(&mut self, packet: &P) -> Result<(), ClientError> {
        let mut line = String::new();
        encode_into(packet, &mut line);
        self.send(&line).await
    }

    /// Selects the character in `slot` (`select`, answered `OK`) and enters the world with it (`game_start`).
    ///
    /// # Errors
    /// [`ClientError::Unexpected`] when the selection is not answered `OK`.
    pub async fn enter_world(&mut self, slot: u8) -> Result<(), ClientError> {
        self.send(&format!("select {slot}")).await?;
        let answer = self.recv().await?;
        if answer != "OK" {
            return Err(ClientError::Unexpected(answer));
        }
        self.send("game_start").await
    }

    /// The next line whose header is `header`, within `wait`; lines with other headers are read and dropped.
    ///
    /// # Errors
    /// [`ClientError::TimedOut`] when none comes in time, [`ClientError::Closed`] when the server closes first.
    pub async fn wait_for(&mut self, header: &str, wait: Duration) -> Result<String, ClientError> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let line = self.recv_within(left).await?;
            if header_of(&line) == header {
                return Ok(line);
            }
        }
    }

    /// Walks to a cell at `speed` (`walk`, with the check value the client computes).
    ///
    /// # Errors
    /// [`ClientError::Io`] when writing fails.
    pub async fn walk(&mut self, x: u16, y: u16, speed: u8) -> Result<(), ClientError> {
        let walk = Walk {
            x,
            y,
            check: Walk::check_of(x, y),
            speed,
        };
        self.send_packet(&walk).await
    }

    /// Says a line to the map (`say`).
    ///
    /// # Errors
    /// [`ClientError::Io`] when writing fails.
    pub async fn say(&mut self, text: &str) -> Result<(), ClientError> {
        self.send_packet(&Say {
            message: ChatText::new(text),
        })
        .await
    }

    /// Asks to take the portal it stands on (`preq`).
    ///
    /// # Errors
    /// [`ClientError::Io`] when writing fails.
    pub async fn take_portal(&mut self) -> Result<(), ClientError> {
        self.send_packet(&TakePortal { confirmed: None }).await
    }

    /// Closes the connection.
    pub async fn close(mut self) {
        let _ = self.stream.shutdown().await;
    }
}

/// The header of a server line (its first word).
#[must_use]
pub fn header_of(line: &str) -> &str {
    line.split(' ').next().unwrap_or("")
}

/// Reads a server line into a packet of `packets`.
///
/// # Errors
/// [`ClientError::Decode`] when the line is not that packet.
pub fn decode<'a, P: Packet<'a>>(line: &'a str) -> Result<P, ClientError> {
    Ok(decode_line::<P>(line)?)
}
