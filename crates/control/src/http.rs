//! MCP over HTTP: a small HTTP/1.1 server on a loopback address, hand-written on tokio with `httparse` (D23). One
//! endpoint, `POST /mcp`, with a bearer token; JSON answers only (no event stream, so `GET` is refused).
//! `docs/spec/toolkit/commands.md`, "HTTP".

use crate::mcp::{Mcp, PROTOCOL_VERSIONS};
use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinSet;
use tokio::time::Instant;

/// The path of the endpoint.
pub const PATH: &str = "/mcp";

/// The most bytes of a request line and its headers.
pub const MAX_HEAD: usize = 8 * 1024;

/// The most headers of a request.
const MAX_HEADERS: usize = 32;

/// The shortest token accepted: 32 characters (a guess costs nothing locally, so it must be long).
pub const MIN_TOKEN_LEN: usize = 32;

/// The longest token accepted: it travels in the request head, which is bounded ([`MAX_HEAD`]).
pub const MAX_TOKEN_LEN: usize = 256;

/// The bearer token every request carries. Compared in constant time; never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(Box<str>);

/// A token that is too short or too long, or holds a character outside printable ASCII (or a space).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadToken;

impl fmt::Display for BadToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the control token must be {MIN_TOKEN_LEN} to {MAX_TOKEN_LEN} printable ASCII characters without spaces"
        )
    }
}

impl std::error::Error for BadToken {}

impl Token {
    /// The token `text`.
    ///
    /// # Errors
    /// [`BadToken`] when it is shorter than [`MIN_TOKEN_LEN`] or longer than [`MAX_TOKEN_LEN`], or holds a space or
    /// a character outside printable ASCII (it travels in an HTTP header).
    pub fn new(text: &str) -> Result<Self, BadToken> {
        if !(MIN_TOKEN_LEN..=MAX_TOKEN_LEN).contains(&text.len()) || !text.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(BadToken);
        }
        Ok(Self(text.into()))
    }

    /// The token's text (for a client that sends it).
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Whether `presented` is the token, in a time that depends only on the token's length and the presented
    /// length, not on where they differ.
    #[must_use]
    pub fn matches(&self, presented: &[u8]) -> bool {
        let expected = self.0.as_bytes();
        let mut differ = u8::from(expected.len() != presented.len());
        for (index, &byte) in expected.iter().enumerate() {
            // Past the presented bytes, compare with a byte that cannot match, without a shortcut.
            differ |= byte ^ presented.get(index).copied().unwrap_or(!byte);
        }
        differ == 0
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}

/// The limits of the HTTP server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpLimits {
    /// Connections open at once; one more is closed at once.
    pub max_connections: usize,
    /// The most bytes of a request body.
    pub max_body: usize,
    /// How long a request may take to arrive, from its first byte (head and body).
    pub request: Duration,
    /// How long an open connection may wait for its next request.
    pub idle: Duration,
    /// How long the client may take to read an answer: a client that stops reading is closed then, and gives its
    /// place back.
    pub write: Duration,
}

impl Default for HttpLimits {
    /// 8 connections, 256 KiB bodies, 10 s per request, 60 s idle, 10 s to take an answer.
    fn default() -> Self {
        Self {
            max_connections: 8,
            max_body: 256 * 1024,
            request: Duration::from_secs(10),
            idle: Duration::from_secs(60),
            write: Duration::from_secs(10),
        }
    }
}

/// What the server needs besides MCP.
#[derive(Clone, Debug)]
pub struct HttpConfig {
    /// The token.
    pub token: Token,
    /// The limits.
    pub limits: HttpLimits,
}

/// The parts of a request head the endpoint reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    /// The method.
    pub method: String,
    /// The path, without its query.
    pub path: String,
    /// The minor HTTP version (`1.0` → 0, `1.1` → 1).
    pub minor: u8,
    /// `Content-Length`, if given and a number.
    pub content_length: Option<usize>,
    /// A `Content-Length` that is not a number, or given twice with two values.
    pub bad_length: bool,
    /// A `Transfer-Encoding` was given (chunked bodies are not read).
    pub transfer_encoding: bool,
    /// The connection ends after this request (`Connection: close`, or HTTP/1.0 without keep-alive).
    pub close: bool,
    /// `Authorization`, as given.
    pub authorization: Option<Vec<u8>>,
    /// `Origin`, as given.
    pub origin: Option<String>,
    /// `Origin` was given more than once (refused: which one a browser meant cannot be told).
    pub origin_twice: bool,
    /// `Content-Type`, as given.
    pub content_type: Option<String>,
    /// `Expect: 100-continue`.
    pub expect_continue: bool,
    /// `MCP-Protocol-Version`, as given.
    pub protocol_version: Option<String>,
}

/// A request head that does not parse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadError {
    /// Not HTTP/1.x.
    Malformed,
    /// More than the server reads ([`MAX_HEAD`] bytes, or too many headers).
    TooLarge,
}

/// Reads a request head from the start of `buf`: `Ok(None)` while it is incomplete, else the head and its length.
///
/// # Errors
/// [`HeadError`] when it is not an HTTP/1.x request head or is too large.
pub fn parse_head(buf: &[u8]) -> Result<Option<(Head, usize)>, HeadError> {
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut request = httparse::Request::new(&mut headers);
    let length = match request.parse(buf) {
        Ok(httparse::Status::Complete(length)) => length,
        Ok(httparse::Status::Partial) if buf.len() >= MAX_HEAD => return Err(HeadError::TooLarge),
        Ok(httparse::Status::Partial) => return Ok(None),
        Err(httparse::Error::TooManyHeaders) => return Err(HeadError::TooLarge),
        Err(_) => return Err(HeadError::Malformed),
    };
    if length > MAX_HEAD {
        return Err(HeadError::TooLarge);
    }
    let minor = request.version.ok_or(HeadError::Malformed)?;
    let path = request.path.ok_or(HeadError::Malformed)?;
    let mut head = Head {
        method: request.method.ok_or(HeadError::Malformed)?.to_owned(),
        path: path.split_once('?').map_or(path, |(path, _)| path).to_owned(),
        minor,
        ..Head::default()
    };
    // The options of every `Connection` field together (RFC 9110 §7.6.1: a list split over fields is one list);
    // `close` wins over `keep-alive`, in any order.
    let (mut asked_close, mut asked_keep_alive) = (false, false);
    for header in request.headers.iter() {
        let value = header.value;
        let text = || String::from_utf8_lossy(value).trim().to_owned();
        let name = header.name;
        if name.eq_ignore_ascii_case("content-length") {
            let parsed = core::str::from_utf8(value)
                .ok()
                .and_then(|v| v.trim().parse::<usize>().ok());
            match (parsed, head.content_length) {
                (Some(length), None) => head.content_length = Some(length),
                (Some(length), Some(before)) if length == before => {}
                _ => head.bad_length = true,
            }
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            head.transfer_encoding = true;
        } else if name.eq_ignore_ascii_case("connection") {
            for option in text().split(',') {
                let option = option.trim();
                asked_close |= option.eq_ignore_ascii_case("close");
                asked_keep_alive |= option.eq_ignore_ascii_case("keep-alive");
            }
        } else if name.eq_ignore_ascii_case("authorization") {
            head.authorization = Some(value.to_vec());
        } else if name.eq_ignore_ascii_case("origin") {
            head.origin_twice |= head.origin.is_some();
            head.origin = Some(text());
        } else if name.eq_ignore_ascii_case("content-type") {
            head.content_type = Some(text());
        } else if name.eq_ignore_ascii_case("expect") {
            head.expect_continue = text().eq_ignore_ascii_case("100-continue");
        } else if name.eq_ignore_ascii_case("mcp-protocol-version") {
            head.protocol_version = Some(text());
        }
    }
    // HTTP/1.0 closes unless asked to keep the connection; 1.1 keeps it unless asked to close.
    head.close = asked_close || (minor == 0 && !asked_keep_alive);
    Ok(Some((head, length)))
}

/// An HTTP answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    /// The status code.
    pub status: u16,
    /// A JSON body, if any.
    pub body: Option<Vec<u8>>,
    /// Whether the connection ends after it.
    pub close: bool,
}

impl Response {
    /// A status without a body.
    #[must_use]
    pub const fn status(status: u16) -> Self {
        Self {
            status,
            body: None,
            close: false,
        }
    }

    /// The same, and the connection ends after it.
    #[must_use]
    pub const fn closing(mut self) -> Self {
        self.close = true;
        self
    }

    /// The bytes on the wire.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let body = self.body.as_deref().unwrap_or_default();
        let mut out = format!(
            "HTTP/1.1 {} {}\r\nContent-Length: {}\r\n",
            self.status,
            reason(self.status),
            body.len()
        );
        if self.body.is_some() {
            out.push_str("Content-Type: application/json\r\n");
        }
        match self.status {
            401 => out.push_str("WWW-Authenticate: Bearer\r\n"),
            405 => out.push_str("Allow: POST\r\n"),
            _ => {}
        }
        if self.close {
            out.push_str("Connection: close\r\n");
        }
        out.push_str("\r\n");
        let mut bytes = out.into_bytes();
        bytes.extend_from_slice(body);
        bytes
    }
}

const fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        _ => "Status",
    }
}

/// Whether an `Origin` header names this machine (a page elsewhere must not reach the server through the user's
/// browser: DNS rebinding; the MCP transport asks servers to check it). The whole value must be a serialized origin,
/// `http` or `https` `://` a host of this machine (`localhost`, `127.0.0.1`, `[::1]`), then at most `:` and a port,
/// and nothing else: `http://localhost:80@evil.example` and `http://[::1].evil.example` are not this machine.
#[must_use]
pub fn local_origin(origin: &str) -> bool {
    let Some((scheme, rest)) = origin.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let (host, after) = if rest.starts_with('[') {
        match rest.split_once(']') {
            Some((_, after)) => (rest.get(..rest.len() - after.len()).unwrap_or_default(), after),
            None => return false,
        }
    } else {
        rest.find(':').map_or((rest, ""), |colon| rest.split_at(colon))
    };
    let port_ok = after.is_empty()
        || after.strip_prefix(':').is_some_and(|port| {
            (1..=5).contains(&port.len()) && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
        });
    port_ok && (host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]")
}

/// The checks of a request's head, before its body is read: the endpoint, the method, the token, the origin, the
/// body's type and length. `Err` is the answer to send instead.
///
/// # Errors
/// The refusal, as an HTTP answer.
pub fn check_head(head: &Head, token: &Token, max_body: usize) -> Result<usize, Response> {
    if head.path != PATH {
        return Err(Response::status(404));
    }
    if head.method != "POST" {
        return Err(Response::status(405));
    }
    let presented = head.authorization.as_deref().and_then(|value| {
        value
            .get(..7)
            .filter(|scheme| scheme.eq_ignore_ascii_case(b"bearer "))
            .and(value.get(7..))
    });
    if !presented.is_some_and(|presented| token.matches(presented.trim_ascii())) {
        return Err(Response::status(401));
    }
    if head.origin_twice || head.origin.as_deref().is_some_and(|origin| !local_origin(origin)) {
        return Err(Response::status(403));
    }
    if head
        .protocol_version
        .as_deref()
        .is_some_and(|version| !PROTOCOL_VERSIONS.contains(&version))
    {
        return Err(Response::status(400));
    }
    if head.transfer_encoding {
        return Err(Response::status(501).closing());
    }
    if head.bad_length {
        return Err(Response::status(400).closing());
    }
    let length = head.content_length.ok_or_else(|| Response::status(411).closing())?;
    if length > max_body {
        return Err(Response::status(413).closing());
    }
    let json = head.content_type.as_deref().is_some_and(|value| {
        value
            .split(';')
            .next()
            .is_some_and(|media| media.trim().eq_ignore_ascii_case("application/json"))
    });
    if !json {
        return Err(Response::status(415));
    }
    Ok(length)
}

/// The running server.
#[derive(Debug)]
pub struct RunningMcp {
    addr: SocketAddr,
    stop: Arc<Notify>,
    task: tokio::task::JoinHandle<()>,
}

/// Why the server did not start.
#[derive(Debug)]
pub enum StartError {
    /// The address is not a loopback address: MCP is for this machine only (`docs/spec/toolkit/commands.md`).
    NotLoopback(SocketAddr),
    /// The port could not be bound.
    Bind(io::Error),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotLoopback(addr) => write!(f, "MCP listens on a loopback address only, not {addr}"),
            Self::Bind(error) => write!(f, "binding the MCP port: {error}"),
        }
    }
}

impl std::error::Error for StartError {}

/// Starts MCP on `bind`, which must be a loopback address.
///
/// # Errors
/// [`StartError`].
pub async fn start(bind: SocketAddr, mcp: Mcp, config: HttpConfig) -> Result<RunningMcp, StartError> {
    if !bind.ip().is_loopback() {
        return Err(StartError::NotLoopback(bind));
    }
    let listener = TcpListener::bind(bind).await.map_err(StartError::Bind)?;
    let addr = listener.local_addr().map_err(StartError::Bind)?;
    let stop = Arc::new(Notify::new());
    let endpoint = Arc::new(Endpoint { mcp, config });
    let task = tokio::spawn(accept(listener, endpoint, Arc::clone(&stop)));
    tracing::info!(%addr, "MCP listening");
    Ok(RunningMcp { addr, stop, task })
}

impl RunningMcp {
    /// The address it listens on.
    #[must_use]
    pub const fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stops listening and ends every connection (a call running on the shards still finishes there; its answer is
    /// dropped).
    pub async fn stop(self) {
        self.stop.notify_one();
        let _ = self.task.await;
    }
}

struct Endpoint {
    mcp: Mcp,
    config: HttpConfig,
}

async fn accept(listener: TcpListener, endpoint: Arc<Endpoint>, stop: Arc<Notify>) {
    let permits = Arc::new(Semaphore::new(endpoint.config.limits.max_connections.max(1)));
    let mut connections = JoinSet::new();
    loop {
        // The stop, else a new connection; connections that ended are reaped on the way.
        let accepted = {
            let mut stopped = std::pin::pin!(stop.notified());
            let mut accepted = std::pin::pin!(listener.accept());
            std::future::poll_fn(|cx| {
                if stopped.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(None);
                }
                while let Poll::Ready(Some(_)) = connections.poll_join_next(cx) {}
                accepted.as_mut().poll(cx).map(Some)
            })
            .await
        };
        let Some(accepted) = accepted else { break };
        let (stream, peer) = match accepted {
            Ok(accepted) => accepted,
            Err(error) => {
                tracing::warn!(%error, "MCP accept failed");
                continue;
            }
        };
        let Ok(permit) = Arc::clone(&permits).try_acquire_owned() else {
            // Over the limit: closed at once, without a task or an answer.
            tracing::warn!(%peer, "MCP: too many connections; one is refused");
            drop(stream);
            continue;
        };
        let endpoint = Arc::clone(&endpoint);
        connections.spawn(async move {
            serve(stream, &endpoint).await;
            drop(permit);
        });
    }
    connections.shutdown().await;
    tracing::info!("MCP stopped");
}

/// One connection: requests one after the other until it closes, a limit passes or a request asks to close.
async fn serve(mut stream: TcpStream, endpoint: &Endpoint) {
    let limits = endpoint.config.limits;
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    loop {
        // The next request: its first byte within the idle time, then all of it within the request time.
        if buf.is_empty() && !read_some(&mut stream, &mut buf, Instant::now() + limits.idle).await {
            return;
        }
        let deadline = Instant::now() + limits.request;
        let (head, head_length) = loop {
            match parse_head(&buf) {
                Ok(Some(parsed)) => break parsed,
                Ok(None) => {
                    if !read_some(&mut stream, &mut buf, deadline).await {
                        return;
                    }
                }
                Err(error) => {
                    let status = if error == HeadError::TooLarge { 431 } else { 400 };
                    write(
                        &mut stream,
                        &Response::status(status).closing().to_bytes(),
                        limits.write,
                    )
                    .await;
                    return;
                }
            }
        };
        buf.drain(..head_length);
        let length = match check_head(&head, &endpoint.config.token, limits.max_body) {
            Ok(length) => length,
            Err(refusal) => {
                // The body of a refused request is not read, so the connection ends unless the request surely has
                // none: a body left (or one framed in a way not read: chunked, a bad length) would be read as the
                // next request. A request that asked to close is closed too.
                let unread = head.transfer_encoding || head.bad_length || head.content_length.is_some_and(|n| n > 0);
                let refusal = if unread || head.close {
                    refusal.closing()
                } else {
                    refusal
                };
                if !write(&mut stream, &refusal.to_bytes(), limits.write).await || refusal.close {
                    return;
                }
                continue;
            }
        };
        if head.expect_continue
            && buf.len() < length
            && !write(&mut stream, b"HTTP/1.1 100 Continue\r\n\r\n", limits.write).await
        {
            return;
        }
        while buf.len() < length {
            if !read_some(&mut stream, &mut buf, deadline).await {
                return;
            }
        }
        let body: Vec<u8> = buf.drain(..length).collect();
        let response = match endpoint.mcp.handle(&body).await {
            Some(answer) => Response {
                status: 200,
                body: Some(answer.to_string().into_bytes()),
                close: head.close,
            },
            None => Response {
                status: 202,
                body: None,
                close: head.close,
            },
        };
        if !write(&mut stream, &response.to_bytes(), limits.write).await || response.close {
            return;
        }
    }
}

/// Writes `bytes` whole within `limit`; `false` when the connection failed or the client did not take them in time
/// (it stopped reading: the connection is then dropped, and its place freed).
async fn write(stream: &mut TcpStream, bytes: &[u8], limit: Duration) -> bool {
    matches!(tokio::time::timeout(limit, stream.write_all(bytes)).await, Ok(Ok(())))
}

/// Reads more bytes into `buf` before `deadline`; `false` when the connection ended, failed or the time passed.
async fn read_some(stream: &mut TcpStream, buf: &mut Vec<u8>, deadline: Instant) -> bool {
    let mut chunk = [0; 4096];
    match tokio::time::timeout_at(deadline, stream.read(&mut chunk)).await {
        Ok(Ok(n)) if n > 0 => {
            buf.extend_from_slice(chunk.get(..n).unwrap_or_default());
            true
        }
        _ => false,
    }
}
