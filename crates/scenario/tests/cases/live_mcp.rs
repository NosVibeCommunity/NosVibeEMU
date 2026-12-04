//! The live backend's MCP requests against a stand-in MCP endpoint (`docs/spec/toolkit/scenarios.md` §2, §5): every
//! request ends by the run's deadline and reports it as the time limit; a shard too busy to answer is asked again.

use scenario::backend::Backend;
use scenario::backend::live::{LiveBackend, LiveServer, saves_answered};
use scenario::error::Error;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How the stand-in answers the `n`th call (from 0) of a command: its text and whether it is an error, or nothing
/// (it holds the connection open without answering).
pub type Answers = fn(&str, usize) -> Option<(String, bool)>;

/// How many times each command was called.
pub type Calls = Arc<Mutex<HashMap<String, usize>>>;

/// An MCP endpoint that answers as `answers` says; its address and the calls it got.
pub fn endpoint(answers: Answers) -> (SocketAddr, Calls) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let calls = Calls::default();
    let counted = Arc::clone(&calls);
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let calls = Arc::clone(&counted);
            std::thread::spawn(move || serve(stream, answers, &calls));
        }
    });
    (addr, calls)
}

fn serve(mut stream: TcpStream, answers: Answers, calls: &Mutex<HashMap<String, usize>>) {
    let mut request = Vec::new();
    let mut chunk = [0; 4096];
    let body = loop {
        let n = stream.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            return;
        }
        request.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&request).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length: usize = head
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().to_owned())
                })
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            if body.len() >= length {
                break body.to_owned();
            }
        }
    };
    let request: Value = serde_json::from_str(&body).unwrap();
    let name = request["params"]["name"].as_str().unwrap_or_default().to_owned();
    let n = {
        let mut calls = calls.lock().unwrap();
        let n = calls.entry(name.clone()).or_default();
        *n += 1;
        *n - 1
    };
    let Some((text, is_error)) = answers(&name, n) else {
        std::thread::sleep(Duration::from_secs(30));
        return;
    };
    let answer = json!({ "jsonrpc": "2.0", "id": 1, "result": {
        "content": [{ "type": "text", "text": text }], "isError": is_error } })
    .to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}",
        answer.len()
    );
}

fn backend(answers: Answers) -> LiveBackend {
    let token = control::http::Token::new("scenario-test-token-0123456789abcdef0123").unwrap();
    let login = SocketAddr::from(([127, 0, 0, 1], 9));
    let server = LiveServer::connect(login, endpoint(answers).0, token).unwrap();
    LiveBackend::new(Arc::new(server)).unwrap()
}

/// A command that does not answer, cut at the run's deadline: the run's time-limit error at the deadline, not an MCP
/// I/O error after MCP's own timeout (council K7).
#[test]
fn a_request_cut_at_the_run_deadline_is_the_time_limit() {
    let mut live = backend(|name, _| match name {
        "time.advance" => Some((json!({ "now_ms": 0 }).to_string(), false)),
        _ => None,
    });
    let started = Instant::now();
    live.set_deadline(started + Duration::from_millis(300));
    let error = live.command("players.list", serde_json::Map::new()).unwrap_err();
    assert!(matches!(error, Error::OutOfTime), "{error}");
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    // Asked for after the deadline: the same, at once.
    assert!(matches!(
        live.command("players.list", serde_json::Map::new()),
        Err(Error::OutOfTime)
    ));
}

/// The end of a run waits until the world holds no session of the script's accounts: a host too busy to list them
/// is asked again (council K10, K7).
#[test]
fn a_busy_answer_is_asked_again() {
    let mut live = backend(|name, n| match name {
        "time.advance" => Some((json!({ "now_ms": 0 }).to_string(), false)),
        "fixture.apply" => Some((json!({ "account": 7 }).to_string(), false)),
        "sessions.list" if n < 2 => Some(("a shard is busy; try again".into(), true)),
        "sessions.list" => Some(("[]".into(), false)),
        _ => None,
    });
    let fixture = scenario::fixture::load(&crate::support::root().join("scenarios/fixtures"), "ada").unwrap();
    live.apply(&fixture).unwrap();
    live.finish().unwrap();
}

/// After a clock advance, a character's saves: answered, pending, left (no shard holds it), or its shard busy (asked
/// again); a shard that is gone is the wait's error, not "the character left" (council K10). The texts are the ones
/// the server's front end writes.
#[test]
fn a_busy_shard_is_not_a_character_that_left() {
    let command = |message: String| {
        Err(Error::Command {
            name: "player.inspect".into(),
            message,
        })
    };
    let unavailable = |error| control::CallError::Unavailable(error).to_string();
    let not_found = control::CallError::Command(game_api::CommandError::NotFound("player")).to_string();
    let save = |sent: u64, answered: u64| Ok(json!({ "save": { "sent": sent, "answered": answered } }));
    assert!(saves_answered(save(2, 2)).unwrap());
    assert!(!saves_answered(save(2, 1)).unwrap());
    assert!(saves_answered(command(not_found)).unwrap(), "left: nothing to wait for");
    assert!(
        !saves_answered(command(unavailable(control::DispatchError::Busy))).unwrap(),
        "busy: again"
    );
    assert!(
        saves_answered(command(unavailable(control::DispatchError::Gone))).is_err(),
        "gone: an error"
    );
    assert!(saves_answered(Ok(json!({}))).is_err());
}
