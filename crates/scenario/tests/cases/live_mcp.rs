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

/// Sets the cancellation flag after `after`, from another thread. (The flag is the process's: nextest runs each test
/// in a process of its own.)
fn signal_after(after: Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(after);
        scenario::cancel::request();
    });
}

/// The server's answer to `time.advance` on a running clock.
pub fn runs() -> String {
    control::CallError::Command(game_api::CommandError::Refused(runtime::CLOCK_RUNS)).to_string()
}

/// Council B S3: only the probe's "the clock runs" lets the start freeze the clock. On a frozen server one of whose
/// shards is poisoned, the probe errs otherwise: the start ends and sends no `time.freeze` at all, neither on nor
/// off, so the clock stays as the operator left it.
#[test]
fn a_probe_that_errs_otherwise_leaves_the_clock_alone() {
    const POISONED: &str = "the clock changed, but a shard is gone or poisoned and did not run the change";
    fn busy() -> String {
        control::CallError::Command(game_api::CommandError::Refused(runtime::CLOCK_BUSY)).to_string()
    }
    fn poisoned(name: &str, _: usize) -> Option<(String, bool)> {
        match name {
            "time.advance" => Some((POISONED.into(), true)),
            "time.freeze" => Some((json!({}).to_string(), false)),
            _ => None,
        }
    }
    fn refused(name: &str, _: usize) -> Option<(String, bool)> {
        match name {
            "time.advance" => Some((busy(), true)),
            "time.freeze" => Some((json!({}).to_string(), false)),
            _ => None,
        }
    }
    for (answers, probe) in [(poisoned as Answers, POISONED.to_owned()), (refused, busy())] {
        let (mcp, calls) = endpoint(answers);
        let error = connect_to(mcp).unwrap_err();
        assert!(
            matches!(&error, Error::Command { name, message } if name == "time.advance" && *message == probe),
            "{error}"
        );
        assert_eq!(calls.lock().unwrap().get("time.freeze"), None, "{probe}");
    }
    assert!(scenario::backend::live::clock_runs(&runs()));
    assert!(!scenario::backend::live::clock_runs(POISONED));
}

fn connect_to(mcp: SocketAddr) -> Result<LiveServer, Error> {
    let token = control::http::Token::new("scenario-test-token-0123456789abcdef0123").unwrap();
    LiveServer::connect(SocketAddr::from(([127, 0, 0, 1], 9)), mcp, token)
}

/// A signal while the live start waits for an MCP that accepts and never answers: the start ends soon with the
/// interrupted outcome, not after MCP's 75 s timeout.
#[test]
fn a_signal_stops_a_live_start_whose_mcp_never_answers() {
    let (mcp, calls) = endpoint(|_, _| None);
    signal_after(Duration::from_millis(300));
    let started = Instant::now();
    let error = connect_to(mcp).unwrap_err();
    assert!(matches!(error, Error::Interrupted), "{error}");
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    // Only the probe was sent: nothing to undo.
    assert_eq!(calls.lock().unwrap().get("time.freeze"), None);
}

/// A signal while the freeze waits for its answer: the freeze may have reached the server, so the start lets the
/// clock run again before it ends (that call is not cut by the signal).
#[test]
fn a_freeze_cut_short_by_a_signal_is_undone() {
    let (mcp, calls) = endpoint(|name, n| match name {
        "time.advance" => Some((runs(), true)),
        // The freeze is never answered; the release is.
        "time.freeze" if n == 0 => None,
        "time.freeze" => Some((json!({}).to_string(), false)),
        _ => None,
    });
    signal_after(Duration::from_millis(300));
    let started = Instant::now();
    let error = connect_to(mcp).unwrap_err();
    assert!(matches!(error, Error::Interrupted), "{error}");
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    assert_eq!(
        calls.lock().unwrap().get("time.freeze").copied(),
        Some(2),
        "frozen, then let go"
    );
}

/// A freeze the server refused froze nothing: no release follows.
#[test]
fn a_refused_freeze_is_not_undone() {
    let (mcp, calls) = endpoint(|name, _| match name {
        "time.advance" => Some((runs(), true)),
        "time.freeze" => Some(("no such command".into(), true)),
        _ => None,
    });
    let error = connect_to(mcp).unwrap_err();
    assert!(matches!(error, Error::Command { .. }), "{error}");
    assert_eq!(calls.lock().unwrap().get("time.freeze").copied(), Some(1));
}

/// A signal after the start froze the clock and before the first scenario: no scenario starts, and the clock is let
/// go.
#[test]
fn a_signal_before_the_first_scenario_still_releases_the_clock() {
    let (mcp, calls) = endpoint(|name, _| match name {
        "time.advance" => Some((runs(), true)),
        "time.freeze" => Some((json!({}).to_string(), false)),
        _ => None,
    });
    let server = Arc::new(connect_to(mcp).unwrap());
    scenario::cancel::request();
    let folder = crate::cases::cli::spinning_suite("before-first");
    let suite = scenario::runner::discover(std::slice::from_ref(&folder)).unwrap();
    let mut ran = Vec::new();
    let released = scenario::runner::run_live_suite(&suite, &server, |scenario, _| ran.push(scenario.name.clone()));
    let _ = std::fs::remove_dir_all(&folder);
    released.unwrap();
    assert!(ran.is_empty(), "{ran:?}");
    assert_eq!(
        calls.lock().unwrap().get("time.freeze").copied(),
        Some(2),
        "frozen, then let go"
    );
}

/// Council B R8: `follow` finds the channel `mz` names by its whole address, not its port alone: two channels may
/// listen on one port at two addresses.
#[test]
fn a_channel_move_is_followed_to_the_channel_at_its_whole_address() {
    use scenario::backend::live::listed_channel;
    use testkit::client::ListedChannel;
    let listed = |addr: &str, port: u16, channel: u8| ListedChannel {
        addr: addr.to_owned(),
        port,
        load: 0,
        channel,
        server_name: "Test".to_owned(),
    };
    let channels = [listed("10.0.0.1", 4001, 1), listed("10.0.0.2", 4001, 2)];
    let at = |addr: &str| listed_channel(&channels, addr.parse().unwrap());
    assert_eq!(at("10.0.0.2:4001"), Some(2));
    assert_eq!(at("10.0.0.1:4001"), Some(1));
    assert_eq!(at("10.0.0.3:4001"), None, "the port alone does not name a channel");
    assert_eq!(at("10.0.0.1:4002"), None);
}

/// Council B R4: a freeze that errs after the clock changed (a shard gone or poisoned before it ran the change, one
/// that did not settle) may have frozen the healthy shards: the start lets the clock run again before it fails. A
/// refusal before the change (a shard without room) leaves it alone. The texts are the server's.
#[test]
fn a_freeze_that_errs_after_the_change_is_undone() {
    fn after(name: &str, n: usize) -> Option<(String, bool)> {
        match name {
            "time.advance" => Some((runs(), true)),
            "time.freeze" if n == 0 => Some((
                "the clock changed, but a shard is gone or poisoned and did not run the change".into(),
                true,
            )),
            "time.freeze" => Some((json!({}).to_string(), false)),
            _ => None,
        }
    }
    let (mcp, calls) = endpoint(after);
    let error = connect_to(mcp).unwrap_err();
    assert!(matches!(error, Error::Command { .. }), "{error}");
    assert_eq!(
        calls.lock().unwrap().get("time.freeze").copied(),
        Some(2),
        "frozen, then let go"
    );

    fn busy(name: &str, _: usize) -> Option<(String, bool)> {
        let refused = control::CallError::Command(game_api::CommandError::Refused(runtime::CLOCK_BUSY));
        match name {
            "time.advance" => Some((runs(), true)),
            "time.freeze" => Some((refused.to_string(), true)),
            _ => None,
        }
    }
    let (mcp, calls) = endpoint(busy);
    assert!(matches!(connect_to(mcp), Err(Error::Command { .. })));
    assert_eq!(
        calls.lock().unwrap().get("time.freeze").copied(),
        Some(1),
        "nothing to undo"
    );
}

#[test]
fn the_errors_a_command_reports_before_it_acts_are_told_apart() {
    use control::CallError;
    use game_api::CommandError;
    use scenario::backend::live::refused_before_change;
    assert!(refused_before_change(&CallError::Unknown.to_string()));
    assert!(refused_before_change(&CallError::Forbidden.to_string()));
    assert!(refused_before_change(
        &CallError::Command(CommandError::Refused(runtime::CLOCK_BUSY)).to_string()
    ));
    assert!(refused_before_change("`ms` is not a number; usage: time.advance <ms>"));
    assert!(!refused_before_change(
        &CallError::Command(CommandError::Refused(runtime::UNSETTLED)).to_string()
    ));
    assert!(!refused_before_change(
        &CallError::Unavailable(control::DispatchError::Gone).to_string()
    ));
}

/// Council P3B (U17): an alias the script uses is sent as the command's name, as MCP takes no aliases; (U6) a script
/// that only staged a plan still has its end bring the folder's content back, the stage dropped with the overlay.
#[test]
fn an_alias_is_sent_by_its_name_and_a_staged_plan_is_reset_at_the_end() {
    let (mcp, calls) = endpoint(|name, _| match name {
        "time.advance" => Some((json!({ "now_ms": 0 }).to_string(), false)),
        "content.apply" => Some((json!({ "result": "unchanged", "version": 1 }).to_string(), false)),
        "content.plan" => Some((json!({ "result": "planned", "plan": 1 }).to_string(), false)),
        "content.overlay" => Some((json!({ "overlay": [] }).to_string(), false)),
        _ => None,
    });
    let token = control::http::Token::new("scenario-test-token-0123456789abcdef0123").unwrap();
    let login = SocketAddr::from(([127, 0, 0, 1], 9));
    let server = Arc::new(LiveServer::connect(login, mcp, token).unwrap());
    let mut live = LiveBackend::new(Arc::clone(&server)).unwrap();
    let answer = live.command("reload", serde_json::Map::new()).unwrap();
    assert_eq!(answer["result"], "unchanged");
    assert_eq!(calls.lock().unwrap().get("content.apply"), Some(&1));
    assert_eq!(calls.lock().unwrap().get("reload"), None);
    live.finish().unwrap();
    assert_eq!(calls.lock().unwrap().get("content.overlay"), Some(&1), "the end resets");

    let mut live = LiveBackend::new(server).unwrap();
    live.command("content_plan", serde_json::Map::new()).unwrap();
    live.finish().unwrap();
    let calls = calls.lock().unwrap();
    assert_eq!(
        calls.get("content.overlay"),
        Some(&2),
        "a staged plan alone is reset too"
    );
    assert_eq!(calls.get("content.apply"), Some(&3));
}

#[test]
fn a_command_s_alias_or_tool_name_resolves_to_its_name() {
    use scenario::backend::command_name;
    assert_eq!(command_name("reload"), Some("content.apply"));
    assert_eq!(command_name("content_rollback"), Some("content.rollback"));
    assert_eq!(command_name("players"), Some("players.list"));
    assert_eq!(command_name("players_list"), Some("players.list"));
    assert_eq!(
        command_name("sessions.list"),
        None,
        "a host command of the server's is sent as given"
    );
}
