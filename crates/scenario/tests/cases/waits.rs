//! Live-mode waits cut by the run's deadline (`docs/spec/toolkit/scenarios.md` §2), on a stand-in for a live server:
//! what a cut wait reports depends on whether the connection is still open.

use crate::support::root;
use scenario::backend::{Applied, Backend, ClientId, Entered, Mode, Setup};
use scenario::error::Error;
use scenario::fixture::Fixture;
use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A live world whose one client's connection is closed or stays silent.
struct Silent {
    closed: bool,
}

impl Backend for Silent {
    fn mode(&self) -> Mode {
        Mode::Live
    }
    fn setup(&mut self, _: Setup) -> Result<(), Error> {
        Ok(())
    }
    fn apply(&mut self, _: &Fixture) -> Result<Applied, Error> {
        Ok(Applied { account: 1 })
    }
    fn enter(&mut self, _: &Fixture, _: u8, _: u8) -> Result<Entered, Error> {
        Ok(Entered {
            client: 0,
            account: 1,
            character: 1,
            name: "Ada".into(),
            // Its whole map join, at once.
            received: vec!["c_info Ada".into(), scenario::backend::JOIN_END.into()],
        })
    }
    fn send(&mut self, _: ClientId, _: &str) -> Result<(), Error> {
        Ok(())
    }
    fn receive(&mut self, _: ClientId, deadline: Instant, _: &mut VecDeque<String>) -> Result<bool, Error> {
        if !self.closed {
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
        }
        Ok(false)
    }
    fn is_closed(&self, _: ClientId) -> bool {
        self.closed
    }
    fn leave(&mut self, _: ClientId) -> Result<(), Error> {
        Ok(())
    }
    fn follow(&mut self, _: ClientId) -> Result<(scenario::backend::Entered, u8), Error> {
        Err(Error::NoMove(String::new()))
    }
    fn command(&mut self, _: &str, _: Map<String, Value>) -> Result<Value, Error> {
        Ok(Value::Null)
    }
    fn advance(&mut self, _: u64) -> Result<u64, Error> {
        Ok(0)
    }
    fn now(&mut self) -> Result<u64, Error> {
        Ok(0)
    }
    fn finish(&mut self) -> Result<Option<String>, Error> {
        Ok(None)
    }
}

/// Runs `source` against [`Silent`] with a run limit of 300 ms (the script's waits ask for 10 s).
fn run(closed: bool, source: &str) -> Result<Option<String>, String> {
    scenario::runner::run_script_within(
        "waits",
        source,
        &root().join("scenarios/fixtures"),
        Box::new(Silent { closed }),
        Duration::from_millis(300),
    )
}

/// A wait the run's deadline cut, on a connection that closed before: the closed connection is the answer (no packet
/// can come), not the time limit (council K8).
#[test]
fn a_cut_wait_on_a_closed_connection_reports_the_connection() {
    let error = run(true, "quick_login('ada'):expect('in', { within_ms = 10000 })").unwrap_err();
    assert!(
        error.contains("no `in` packet within 10000 ms (the connection is closed)"),
        "{error}"
    );
    run(true, "quick_login('ada'):expect_none('in', { within_ms = 10000 })").unwrap();
    // Open, the cut wait proved nothing: the time limit.
    for source in [
        "quick_login('ada'):expect('in', { within_ms = 10000 })",
        "quick_login('ada'):expect_none('in', { within_ms = 10000 })",
    ] {
        let error = run(false, source).unwrap_err();
        assert!(error.contains("wall-clock limit"), "{source}: {error}");
    }
}
