//! A client of the MCP endpoint: `server control` and the scenario runner's live mode call commands through it. One
//! blocking request per call, on its own connection.

use crate::http::{PATH, Token};
use serde_json::{Map, Value, json};
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The most bytes of an answer the client reads.
pub const MAX_ANSWER: usize = 16 * 1024 * 1024;

/// How often a call with a cancellation flag ([`McpClient::cancelled_by`]) looks at it while it waits.
const CANCEL_POLL: Duration = Duration::from_millis(100);

/// What a command answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolAnswer {
    /// The answer (JSON) or, when `is_error`, why it failed.
    pub text: String,
    /// Whether the command failed.
    pub is_error: bool,
}

/// Why a call did not get an answer.
#[derive(Debug)]
pub enum ClientError {
    /// The connection failed.
    Io(io::Error),
    /// The server answered with an HTTP error (401: wrong token).
    Status(u16),
    /// The answer is not a JSON-RPC answer of MCP.
    Malformed(&'static str),
    /// The server refused the call (no such tool, bad parameters): the JSON-RPC error's code and message.
    Rpc(i64, String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "MCP connection: {error}"),
            Self::Status(401) => f.write_str("the server refused the token (HTTP 401)"),
            Self::Status(status) => write!(f, "the server answered HTTP {status}"),
            Self::Malformed(what) => write!(f, "the server's answer is malformed: {what}"),
            Self::Rpc(code, message) => write!(f, "{message} ({code})"),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<io::Error> for ClientError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// A client of one server.
#[derive(Debug, Clone)]
pub struct McpClient {
    addr: SocketAddr,
    token: Token,
    timeout: Duration,
    cancel: Option<&'static AtomicBool>,
}

impl McpClient {
    /// A client of the server at `addr` with `token`; each call takes at most `timeout` from its start to its answer
    /// (connecting, writing and reading together: an answer dribbled slowly fails with
    /// [`io::ErrorKind::TimedOut`] once the time is up). A `wait.*` command waits up to its own timeout, so give
    /// more.
    #[must_use]
    pub const fn new(addr: SocketAddr, token: Token, timeout: Duration) -> Self {
        Self {
            addr,
            token,
            timeout,
            cancel: None,
        }
    }

    /// The same client, whose calls also end when `flag` is set (a signal stopped the caller): looked at before a
    /// call and at least every 100 ms while it waits; such a call fails with [`io::ErrorKind::Interrupted`].
    #[must_use]
    pub const fn cancelled_by(mut self, flag: &'static AtomicBool) -> Self {
        self.cancel = Some(flag);
        self
    }

    /// Runs the command `name` (dotted, or its tool name) with `arguments`.
    ///
    /// # Errors
    /// [`ClientError`] when no answer came; a command that failed is an answer with `is_error`.
    pub fn call(&self, name: &str, arguments: Map<String, Value>) -> Result<ToolAnswer, ClientError> {
        let result = self.request("tools/call", json!({ "name": name, "arguments": arguments }))?;
        let text = result
            .get("content")
            .and_then(Value::as_array)
            .and_then(|content| content.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
            .ok_or(ClientError::Malformed("no text content"))?;
        Ok(ToolAnswer {
            text: text.to_owned(),
            is_error: result.get("isError").and_then(Value::as_bool).unwrap_or(false),
        })
    }

    /// The tools the server offers (MCP's `tools/list`): each with its name, description and input schema.
    ///
    /// # Errors
    /// [`ClientError`].
    pub fn tools(&self) -> Result<Vec<Value>, ClientError> {
        let result = self.request("tools/list", json!({}))?;
        match result.get("tools") {
            Some(Value::Array(tools)) => Ok(tools.clone()),
            _ => Err(ClientError::Malformed("no tools")),
        }
    }

    /// One JSON-RPC request; its `result`. A cancelled wait inside it ([`Cancelled`]) becomes the documented
    /// [`io::ErrorKind::Interrupted`].
    fn request(&self, method: &str, params: Value) -> Result<Value, ClientError> {
        self.exchange(method, params).map_err(|error| match error {
            ClientError::Io(error) if Cancelled::is(&error) => ClientError::Io(io::ErrorKind::Interrupted.into()),
            other => other,
        })
    }

    /// [`request`](Self::request), whose cancellation is still a [`Cancelled`] error.
    fn exchange(&self, method: &str, params: Value) -> Result<Value, ClientError> {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
        let deadline = Instant::now() + self.timeout;
        if self.cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            return Err(ClientError::Io(io::ErrorKind::Interrupted.into()));
        }
        let stream = TcpStream::connect_timeout(&self.addr, left(deadline)?)?;
        let mut stream = Bounded {
            stream,
            deadline,
            cancel: self.cancel,
        };
        let head = format!(
            "POST {PATH} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\n\
             Accept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.addr,
            self.token.expose(),
            body.len()
        );
        stream.write_all(head.as_bytes())?;
        stream.write_all(body.as_bytes())?;
        let (status, answer) = read_response(&mut stream)?;
        if status != 200 {
            return Err(ClientError::Status(status));
        }
        let answer: Value = serde_json::from_slice(&answer).map_err(|_| ClientError::Malformed("not JSON"))?;
        if let Some(error) = answer.get("error") {
            let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
            let message = error.get("message").and_then(Value::as_str).unwrap_or_default();
            return Err(ClientError::Rpc(code, message.to_owned()));
        }
        answer.get("result").cloned().ok_or(ClientError::Malformed("no result"))
    }
}

/// What is left until `deadline`; [`io::ErrorKind::TimedOut`] when nothing is.
fn left(deadline: Instant) -> io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        Err(io::ErrorKind::TimedOut.into())
    } else {
        Ok(left)
    }
}

/// The error of a wait cut by the cancellation flag. Its kind is [`io::ErrorKind::Other`], not
/// [`io::ErrorKind::Interrupted`]: `write_all` and `read_to_end` retry an interrupted call, so they would spin on the
/// set flag until the deadline.
#[derive(Debug)]
struct Cancelled;

impl Cancelled {
    /// A new cancellation error.
    fn error() -> io::Error {
        io::Error::other(Self)
    }

    /// Whether `error` is a cancellation.
    fn is(error: &io::Error) -> bool {
        error.get_ref().is_some_and(|inner| inner.is::<Self>())
    }
}

impl fmt::Display for Cancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// A connection whose every read and write ends by one deadline: each waits at most what is left of it. With a
/// cancellation flag, a wait is cut in slices of [`CANCEL_POLL`] and ends with [`Cancelled`] once the flag is set (a
/// slice that ends without data moved nothing, so the next one goes on where it stopped).
struct Bounded {
    stream: TcpStream,
    deadline: Instant,
    cancel: Option<&'static AtomicBool>,
}

impl Bounded {
    /// How long the next wait may take; [`Cancelled`] once the flag is set.
    fn slice(&self) -> io::Result<Duration> {
        let left = left(self.deadline)?;
        match self.cancel {
            Some(flag) if flag.load(Ordering::SeqCst) => Err(Cancelled::error()),
            Some(_) => Ok(left.min(CANCEL_POLL)),
            None => Ok(left),
        }
    }

    /// Whether a wait that ended with `error` goes on with another slice.
    fn again(&self, error: &io::Error) -> bool {
        self.cancel.is_some() && matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
    }
}

impl Read for Bounded {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            self.stream.set_read_timeout(Some(self.slice()?))?;
            match self.stream.read(buf) {
                Err(error) if self.again(&error) => {}
                read => return read,
            }
        }
    }
}

impl Write for Bounded {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            self.stream.set_write_timeout(Some(self.slice()?))?;
            match self.stream.write(buf) {
                Err(error) if self.again(&error) => {}
                written => return written,
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// Reads one HTTP answer: its status and body (`Content-Length`, or to the end of the connection).
fn read_response(stream: &mut impl Read) -> Result<(u16, Vec<u8>), ClientError> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0; 4096];
    let (status, head_length, length) = loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Err(ClientError::Malformed("the connection ended in the head"));
        }
        buf.extend_from_slice(chunk.get(..n).unwrap_or_default());
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut response = httparse::Response::new(&mut headers);
        match response.parse(&buf) {
            Ok(httparse::Status::Complete(head_length)) => {
                let status = response.code.ok_or(ClientError::Malformed("no status"))?;
                let length = response
                    .headers
                    .iter()
                    .find(|h| h.name.eq_ignore_ascii_case("content-length"))
                    .and_then(|h| core::str::from_utf8(h.value).ok()?.trim().parse::<usize>().ok());
                break (status, head_length, length);
            }
            Ok(httparse::Status::Partial) if buf.len() < 64 * 1024 => {}
            _ => return Err(ClientError::Malformed("not an HTTP answer")),
        }
    };
    let mut body = buf.split_off(head_length);
    match length {
        Some(length) if length > MAX_ANSWER => return Err(ClientError::Malformed("the answer is too large")),
        Some(length) => {
            while body.len() < length {
                let n = stream.read(&mut chunk)?;
                if n == 0 {
                    return Err(ClientError::Malformed("the connection ended in the body"));
                }
                body.extend_from_slice(chunk.get(..n).unwrap_or_default());
            }
            body.truncate(length);
        }
        None => {
            stream.take(MAX_ANSWER as u64).read_to_end(&mut body)?;
        }
    }
    Ok((status, body))
}
