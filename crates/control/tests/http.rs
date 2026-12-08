//! HTTP: the request head, its checks, the token, and the server with its client over a real socket.

use crate::support::{answers, control};
use control::Mode;
use control::client::{ClientError, McpClient};
use control::http::{
    self, Head, HeadError, HttpConfig, HttpLimits, MAX_HEAD, Response, StartError, Token, check_head, local_origin,
    parse_head,
};
use control::mcp::Mcp;
use serde_json::{Map, json};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

fn token() -> Token {
    Token::new(TOKEN).unwrap()
}

#[test]
fn the_token_is_long_printable_and_compared_whole() {
    assert!(Token::new("short").is_err());
    assert!(Token::new("0123456789abcdef0123456789abcde f").is_err());
    assert!(Token::new("0123456789abcdef0123456789abcdeé").is_err());
    assert!(Token::new(&"x".repeat(control::http::MAX_TOKEN_LEN)).is_ok());
    assert!(Token::new(&"x".repeat(control::http::MAX_TOKEN_LEN + 1)).is_err());
    let token = token();
    assert!(token.matches(TOKEN.as_bytes()));
    assert!(!token.matches(b"0123456789abcdef0123456789abcdeF"));
    assert!(!token.matches(b"0123456789abcdef0123456789abcde"));
    assert!(!token.matches(b"0123456789abcdef0123456789abcdef0"));
    assert!(!token.matches(b""));
    assert_eq!(format!("{token:?}"), "Token(..)");
}

fn head(text: &str) -> Head {
    let (head, length) = parse_head(text.as_bytes()).unwrap().unwrap();
    assert_eq!(length, text.len());
    head
}

#[test]
fn a_head_is_read_once_complete() {
    let text = "POST /mcp?x=1 HTTP/1.1\r\nAuthorization: Bearer abc\r\ncontent-length: 12\r\nContent-Type: \
                application/json; charset=utf-8\r\nOrigin: http://localhost:3000\r\nExpect: 100-continue\r\n\
                MCP-Protocol-Version: 2025-06-18\r\n\r\n";
    let head = head(text);
    assert_eq!(
        (head.method.as_str(), head.path.as_str(), head.minor),
        ("POST", "/mcp", 1)
    );
    assert_eq!(head.content_length, Some(12));
    assert_eq!(head.authorization.as_deref(), Some(&b"Bearer abc"[..]));
    assert_eq!(head.origin.as_deref(), Some("http://localhost:3000"));
    assert!(head.expect_continue && !head.close && !head.transfer_encoding && !head.bad_length);
    assert_eq!(head.protocol_version.as_deref(), Some("2025-06-18"));
    // Incomplete: wait for more.
    assert_eq!(parse_head(&text.as_bytes()[..text.len() - 2]), Ok(None));
    // HTTP/1.0 closes unless asked to keep the connection; 1.1 closes when asked.
    assert!(self::head("POST /mcp HTTP/1.0\r\n\r\n").close);
    assert!(!self::head("POST /mcp HTTP/1.0\r\nConnection: keep-alive\r\n\r\n").close);
    assert!(self::head("POST /mcp HTTP/1.1\r\nConnection: Close\r\n\r\n").close);
    // Council J9: the options of every `Connection` field count, and `close` wins whatever comes after it.
    for version in ["1.0", "1.1"] {
        let text = format!("POST /mcp HTTP/{version}\r\nConnection: close\r\nConnection: keep-alive\r\n\r\n");
        assert!(self::head(&text).close, "{version}");
        let text = format!("POST /mcp HTTP/{version}\r\nConnection: keep-alive, Close\r\n\r\n");
        assert!(self::head(&text).close, "{version}");
    }
    assert!(!self::head("POST /mcp HTTP/1.0\r\nConnection: Upgrade\r\nConnection: Keep-Alive\r\n\r\n").close);
    // Two lengths that differ.
    assert!(self::head("POST /mcp HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n").bad_length);
    assert!(self::head("POST /mcp HTTP/1.1\r\nContent-Length: x\r\n\r\n").bad_length);
}

#[test]
fn a_head_too_large_or_not_http_is_refused() {
    assert_eq!(parse_head(b"\x16\x03\x01 hello\r\n\r\n"), Err(HeadError::Malformed));
    let long = format!("POST /mcp HTTP/1.1\r\nX: {}", "a".repeat(MAX_HEAD));
    assert_eq!(parse_head(long.as_bytes()), Err(HeadError::TooLarge));
    let many: String = (0..40).map(|n| format!("X-{n}: 1\r\n")).collect();
    assert_eq!(
        parse_head(format!("POST /mcp HTTP/1.1\r\n{many}\r\n").as_bytes()),
        Err(HeadError::TooLarge)
    );
}

#[test]
fn only_local_origins_pass() {
    for origin in [
        "http://localhost",
        "http://localhost:8080",
        "https://127.0.0.1:1",
        "http://[::1]:80",
        "HTTP://LOCALHOST",
    ] {
        assert!(local_origin(origin), "{origin}");
    }
    for origin in [
        "http://evil.example",
        "http://localhost.evil.example",
        "null",
        "file://localhost",
        "http://127.0.0.2",
        // Council G12: the whole origin is read, not its first characters.
        "http://localhost:80@evil.example",
        "http://[::1].evil.example",
        "http://[::1]evil.example",
        "http://localhost/",
        "http://localhost:",
        "http://localhost:99999",
        "http://localhost:80:80",
        "http://[::1",
        "http://::1",
    ] {
        assert!(!local_origin(origin), "{origin}");
    }
}

fn status(text: &str) -> Result<usize, u16> {
    check_head(&head(text), &token(), 100).map_err(|refusal| refusal.status)
}

#[test]
fn every_check_of_a_head_has_its_status() {
    let good = format!("POST /mcp HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\n");
    assert_eq!(status(&format!("{good}Content-Length: 5\r\n\r\n")), Ok(5));
    assert_eq!(
        status(&format!("{good}Content-Length: 5\r\nOrigin: http://localhost\r\n\r\n")),
        Ok(5)
    );
    // The scheme is case-insensitive.
    let lower = good.replace("Bearer", "bearer");
    assert_eq!(status(&format!("{lower}Content-Length: 5\r\n\r\n")), Ok(5));
    assert_eq!(
        status(&format!("{}Content-Length: 5\r\n\r\n", good.replace("/mcp", "/"))),
        Err(404)
    );
    assert_eq!(
        status(&format!("{}Content-Length: 5\r\n\r\n", good.replace("POST", "GET"))),
        Err(405)
    );
    assert_eq!(
        status(&format!("{}Content-Length: 5\r\n\r\n", good.replace(TOKEN, "wrong"))),
        Err(401)
    );
    assert_eq!(
        status(&format!("{}Content-Length: 5\r\n\r\n", good.replace("Bearer", "Basic"))),
        Err(401)
    );
    assert_eq!(status("POST /mcp HTTP/1.1\r\nContent-Length: 5\r\n\r\n"), Err(401));
    assert_eq!(
        status(&format!(
            "{good}Content-Length: 5\r\nOrigin: http://evil.example\r\n\r\n"
        )),
        Err(403)
    );
    // Council G12: two origins, even both local, are refused.
    assert_eq!(
        status(&format!(
            "{good}Content-Length: 5\r\nOrigin: http://localhost\r\nOrigin: http://localhost\r\n\r\n"
        )),
        Err(403)
    );
    assert_eq!(
        status(&format!(
            "{good}Content-Length: 5\r\nMCP-Protocol-Version: 2020-01-01\r\n\r\n"
        )),
        Err(400)
    );
    assert_eq!(status(&format!("{good}Transfer-Encoding: chunked\r\n\r\n")), Err(501));
    assert_eq!(status(&format!("{good}\r\n")), Err(411));
    assert_eq!(status(&format!("{good}Content-Length: 101\r\n\r\n")), Err(413));
    assert_eq!(
        status(&format!(
            "{}Content-Length: 5\r\n\r\n",
            good.replace("application/json", "text/plain")
        )),
        Err(415)
    );
}

#[test]
fn an_answer_is_written_with_its_length_and_headers() {
    let answer = Response {
        status: 200,
        body: Some(b"{}".to_vec()),
        close: true,
    };
    assert_eq!(
        String::from_utf8(answer.to_bytes()).unwrap(),
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{}"
    );
    let refusal = String::from_utf8(Response::status(401).to_bytes()).unwrap();
    assert_eq!(
        refusal,
        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nWWW-Authenticate: Bearer\r\n\r\n"
    );
}

fn tokio() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn server(rt: &tokio::runtime::Runtime, limits: HttpLimits) -> http::RunningMcp {
    let (control, _) = control(Mode::Development, vec![answers(Ok(Ok("[\"a\"]".into())))]);
    let mcp = Mcp::new(control, "nosvibe", "0.0.0");
    let config = HttpConfig { token: token(), limits };
    rt.block_on(http::start("127.0.0.1:0".parse().unwrap(), mcp, config))
        .unwrap()
}

fn client(addr: SocketAddr, token: &str) -> McpClient {
    McpClient::new(addr, Token::new(token).unwrap(), Duration::from_secs(5))
}

#[test]
fn the_client_calls_commands_over_a_real_socket() {
    let rt = tokio();
    let server = server(&rt, HttpLimits::default());
    let client = client(server.local_addr(), TOKEN);
    let answer = client.call("players.list", Map::new()).unwrap();
    assert_eq!((answer.text.as_str(), answer.is_error), ("[\"a\"]", false));
    let answer = client
        .call("echo", json!({ "text": "a b" }).as_object().unwrap().clone())
        .unwrap();
    assert_eq!((answer.text.as_str(), answer.is_error), ("\"\\ntext=a b\"", false));
    assert_eq!(client.tools().unwrap().len(), 6);
    let wrong = self::client(server.local_addr(), "fedcba9876543210fedcba9876543210");
    assert!(matches!(
        wrong.call("players.list", Map::new()),
        Err(ClientError::Status(401))
    ));
    assert!(matches!(
        client.call("nothing", Map::new()),
        Err(ClientError::Rpc(-32602, _))
    ));
    rt.block_on(server.stop());
    assert!(client.call("players.list", Map::new()).is_err(), "stopped");
}

fn exchange(stream: &mut TcpStream, request: &str) -> String {
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = vec![0; 4096];
    let n = stream.read(&mut answer).unwrap();
    String::from_utf8_lossy(&answer[..n]).into_owned()
}

fn ping(close: bool) -> String {
    let body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}";
    format!(
        "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: \
         {}\r\n{}\r\n{body}",
        body.len(),
        if close { "Connection: close\r\n" } else { "" }
    )
}

#[test]
fn a_connection_serves_requests_one_after_the_other_and_answers_a_notification_with_202() {
    let rt = tokio();
    let server = server(&rt, HttpLimits::default());
    let mut stream = TcpStream::connect(server.local_addr()).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert!(exchange(&mut stream, &ping(false)).starts_with("HTTP/1.1 200 OK\r\n"));
    let note = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}";
    let request = format!(
        "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: \
         {}\r\n\r\n{note}",
        note.len()
    );
    assert_eq!(
        exchange(&mut stream, &request),
        "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n"
    );
    // A refusal without a body keeps the connection.
    let get = "GET /mcp HTTP/1.1\r\n\r\n";
    assert!(exchange(&mut stream, get).starts_with("HTTP/1.1 405 Method Not Allowed\r\n"));
    let answer = exchange(&mut stream, &ping(true));
    assert!(
        answer.contains("Connection: close\r\n") && answer.ends_with("\"result\":{}}"),
        "{answer}"
    );
    let mut rest = Vec::new();
    assert_eq!(stream.read_to_end(&mut rest).unwrap(), 0, "closed after the answer");
    rt.block_on(server.stop());
}

#[test]
fn a_body_is_read_after_100_continue_and_a_refused_one_ends_the_connection() {
    let rt = tokio();
    let server = server(&rt, HttpLimits::default());
    let mut stream = TcpStream::connect(server.local_addr()).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}";
    let head = format!(
        "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: \
         {}\r\nExpect: 100-continue\r\n\r\n",
        body.len()
    );
    assert_eq!(exchange(&mut stream, &head), "HTTP/1.1 100 Continue\r\n\r\n");
    assert!(exchange(&mut stream, body).starts_with("HTTP/1.1 200 OK\r\n"));
    // A wrong token with a body: refused, and the body is not read.
    let wrong = ping(false).replace(TOKEN, "nope");
    assert!(exchange(&mut stream, &wrong).starts_with("HTTP/1.1 401 Unauthorized\r\n"));
    let mut rest = Vec::new();
    assert_eq!(stream.read_to_end(&mut rest).unwrap(), 0);
    rt.block_on(server.stop());
}

#[test]
fn a_connection_over_the_limit_is_closed_and_a_silent_one_times_out() {
    let rt = tokio();
    let limits = HttpLimits {
        max_connections: 1,
        idle: Duration::from_millis(300),
        ..HttpLimits::default()
    };
    let server = server(&rt, limits);
    let mut first = TcpStream::connect(server.local_addr()).unwrap();
    first.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert!(exchange(&mut first, &ping(false)).starts_with("HTTP/1.1 200"));
    let mut second = TcpStream::connect(server.local_addr()).unwrap();
    second.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut rest = Vec::new();
    // Closed at once: nothing to read (a reset is fine too).
    assert!(second.read_to_end(&mut rest).map_or(true, |n| n == 0));
    // The first, silent past the idle time, is closed; then a new one is served.
    assert_eq!(first.read_to_end(&mut rest).unwrap(), 0);
    std::thread::sleep(Duration::from_millis(100));
    let mut third = TcpStream::connect(server.local_addr()).unwrap();
    third.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert!(exchange(&mut third, &ping(true)).starts_with("HTTP/1.1 200"));
    rt.block_on(server.stop());
}

#[test]
fn a_head_too_large_is_answered_431_and_mcp_listens_on_loopback_only() {
    let rt = tokio();
    let server = server(&rt, HttpLimits::default());
    let mut stream = TcpStream::connect(server.local_addr()).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let long = format!("POST /mcp HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(MAX_HEAD));
    assert!(exchange(&mut stream, &long).starts_with("HTTP/1.1 431 "));
    rt.block_on(server.stop());
    let (control, _) = control(Mode::Development, vec![]);
    let config = HttpConfig {
        token: token(),
        limits: HttpLimits::default(),
    };
    let started = rt.block_on(http::start(
        "0.0.0.0:0".parse().unwrap(),
        Mcp::new(control, "n", "0"),
        config,
    ));
    assert!(matches!(started, Err(StartError::NotLoopback(_))));
}

/// Council G11: a refused request whose body is not read, framed in a way the server does not read, or that asked to
/// close, ends the connection: its body is never read as the next request, and it holds no place for the idle time.
#[test]
fn a_refusal_with_a_body_left_or_asked_to_close_ends_the_connection() {
    let rt = tokio();
    let server = server(&rt, HttpLimits::default());
    let refusals = [
        // A wrong token with a chunked body (refused before its framing is looked at).
        "POST /mcp HTTP/1.1\r\nAuthorization: Bearer nope\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n"
            .to_owned(),
        // A wrong token with two lengths.
        "POST /mcp HTTP/1.1\r\nContent-Length: 2\r\nContent-Length: 3\r\n\r\nabc".to_owned(),
        // No body, but asked to close; and HTTP/1.0, which closes by default.
        "GET /mcp HTTP/1.1\r\nConnection: close\r\n\r\n".to_owned(),
        "GET /mcp HTTP/1.0\r\n\r\n".to_owned(),
    ];
    for request in refusals {
        let mut stream = TcpStream::connect(server.local_addr()).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        let answer = String::from_utf8_lossy(&answer);
        assert!(answer.starts_with("HTTP/1.1 4"), "{request:?}: {answer}");
        assert!(answer.contains("Connection: close\r\n"), "{request:?}: {answer}");
        assert_eq!(answer.matches("HTTP/1.1").count(), 1, "one answer: {answer}");
    }
    rt.block_on(server.stop());
}

/// Council G10: a client that sends requests and stops reading the answers is closed once an answer waits longer than
/// the write limit, and its place goes to the next connection.
#[test]
fn a_client_that_stops_reading_is_closed_at_the_write_limit() {
    let rt = tokio();
    let limits = HttpLimits {
        max_connections: 1,
        write: Duration::from_millis(200),
        ..HttpLimits::default()
    };
    let server = server(&rt, limits);
    let stalled = TcpStream::connect(server.local_addr()).unwrap();
    let list = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}";
    let request = format!(
        "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: \
         {}\r\n\r\n{list}",
        list.len()
    );
    // Requests until the server closes the connection; the answers are never read, so they fill the buffers.
    let mut writer = stalled.try_clone().unwrap();
    writer.set_write_timeout(Some(Duration::from_secs(30))).unwrap();
    let sent = std::thread::spawn(move || {
        let mut sent = 0_usize;
        while sent < 1 << 30 && writer.write_all(request.as_bytes()).is_ok() {
            sent += request.len();
        }
        sent
    });
    let sent = sent.join().unwrap();
    assert!(sent < 1 << 30, "the server closed the connection");
    // The place is free again.
    let mut next = TcpStream::connect(server.local_addr()).unwrap();
    next.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert!(exchange(&mut next, &ping(true)).starts_with("HTTP/1.1 200"));
    drop(stalled);
    rt.block_on(server.stop());
}

#[test]
fn a_call_ends_at_the_client_timeout_however_slowly_the_answer_comes() {
    // A server that sends the head at once, then one byte of the body every 100 ms: each read gets something well
    // within the timeout, so only a bound on the whole call stops it (40 bytes would take 4 s).
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 4096];
        let _ = stream.read(&mut request);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 40\r\n\r\n");
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(100));
            if stream.write_all(b" ").is_err() {
                break;
            }
        }
    });
    let client = McpClient::new(addr, token(), Duration::from_millis(500));
    let started = std::time::Instant::now();
    let error = client.call("players.list", Map::new()).unwrap_err();
    let took = started.elapsed();
    assert!(
        matches!(&error, ClientError::Io(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)),
        "{error}"
    );
    assert!(took < Duration::from_millis(1500), "the call took {took:?}");
    server.join().unwrap();
}

#[test]
fn a_call_with_a_cancellation_flag_ends_soon_after_it_is_set() {
    static CANCELLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    // A server that reads the request and never answers.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 4096];
        let _ = stream.read(&mut request);
        std::thread::sleep(Duration::from_secs(30));
    });
    let client = McpClient::new(addr, token(), Duration::from_secs(20)).cancelled_by(&CANCELLED);
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(300));
        CANCELLED.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let started = std::time::Instant::now();
    let error = client.call("players.list", Map::new()).unwrap_err();
    let took = started.elapsed();
    assert!(
        matches!(&error, ClientError::Io(e) if e.kind() == std::io::ErrorKind::Interrupted),
        "{error}"
    );
    assert!(took < Duration::from_secs(2), "the call took {took:?}");
    // Set before a call: it does not start.
    assert!(matches!(
        client.call("players.list", Map::new()),
        Err(ClientError::Io(e)) if e.kind() == std::io::ErrorKind::Interrupted
    ));
}

/// Sets `flag` after `after`, from another thread.
fn cancel_after(flag: &'static std::sync::atomic::AtomicBool, after: Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(after);
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
    });
}

#[test]
fn a_cancelled_call_ends_soon_while_it_reads_a_body_without_length() {
    static CANCELLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    // A server that answers a head without `Content-Length` (the body runs to the end of the connection), one byte of
    // it, then stalls: the client is reading to the end when the flag is set.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 4096];
        let _ = stream.read(&mut request);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{");
        std::thread::sleep(Duration::from_secs(30));
    });
    let client = McpClient::new(addr, token(), Duration::from_secs(20)).cancelled_by(&CANCELLED);
    cancel_after(&CANCELLED, Duration::from_millis(300));
    let started = std::time::Instant::now();
    let error = client.call("players.list", Map::new()).unwrap_err();
    let took = started.elapsed();
    assert!(
        matches!(&error, ClientError::Io(e) if e.kind() == std::io::ErrorKind::Interrupted),
        "{error}"
    );
    assert!(took < Duration::from_secs(2), "the call took {took:?}");
}

#[test]
fn a_cancelled_call_ends_soon_while_it_writes_to_a_server_that_does_not_read() {
    static CANCELLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    // A server that accepts and never reads: a request of 32 MiB fills the sockets' buffers and the write waits.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        std::thread::sleep(Duration::from_secs(30));
        drop(stream);
    });
    let mut arguments = Map::new();
    arguments.insert("padding".to_owned(), json!("x".repeat(32 * 1024 * 1024)));
    let client = McpClient::new(addr, token(), Duration::from_secs(20)).cancelled_by(&CANCELLED);
    cancel_after(&CANCELLED, Duration::from_millis(300));
    let started = std::time::Instant::now();
    let error = client.call("players.list", arguments).unwrap_err();
    let took = started.elapsed();
    assert!(
        matches!(&error, ClientError::Io(e) if e.kind() == std::io::ErrorKind::Interrupted),
        "{error}"
    );
    assert!(took < Duration::from_secs(2), "the call took {took:?}");
}
