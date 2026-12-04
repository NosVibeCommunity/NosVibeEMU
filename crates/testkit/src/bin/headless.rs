//! The live rung: runs the headless client through the whole lobby of a running server.
//!
//! ```text
//! HEADLESS_SECRET=<password> cargo run -p testkit --bin headless -- --login 127.0.0.1:4000 --account alice --password
//! cargo run -p server -- token issue alice --config my.toml \
//!     | cargo run -p testkit --bin headless -- --login 127.0.0.1:4000 --account alice --code
//! ```
//!
//! `--password` and `--code` say which secret it is; the secret itself never goes on the command line (any user of
//! the machine can read a process's arguments). It comes from the [`SECRET_VARIABLE`] environment variable, or, when
//! that is unset, from the first line of standard input when that is piped: typed on a terminal it would be shown, so
//! a terminal is refused. An argument it does not understand is reported by its position, never printed (it may be a
//! secret given by mistake, as in `--password hunter2`); so is one that is not valid UTF-8.
//!
//! It signs in, enters a channel, creates a character when the account has none, selects the first one, sends
//! `game_start`, reads where it stands, walks onto its own cell (accepted) and far off the map (refused, put back),
//! and checks the connection stays open. Each step is printed; the exit code is 0 when all passed.
//! `docs/spec/connection/sessions.md`, "Live check", lists what only the real client can check.

use packets::handshake::LAUNCHER_PASSWORD;
use packets::movement::{Condition, Teleported};
use packets::world::map::MapArrival;
use std::ffi::OsString;
use std::io::{BufRead, IsTerminal};
use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;
use testkit::client::{self, ChannelClient, ClientError, LoginAnswer};

/// The environment variable that holds the password or the launcher code.
const SECRET_VARIABLE: &str = "HEADLESS_SECRET";

/// Which secret signs in.
#[derive(Clone, Copy)]
enum Secret {
    Password,
    Code,
}

struct Args {
    login: SocketAddr,
    account: String,
    password: Option<String>,
    code: Option<String>,
    channel: u8,
    version: Option<String>,
    create: String,
}

const USAGE: &str = "usage: headless --login <addr:port> --account <name> (--password | --code) \
                     [--channel <n>] [--version <client version>] [--create <new character name>]\n\
                     the password or launcher code is read from HEADLESS_SECRET, or else from the first line of piped stdin";

/// An argument as text, or its position (from 1) when it is not valid UTF-8: never printed, as it may be a secret.
fn text(index: usize, argument: OsString) -> Result<String, String> {
    argument.into_string().map_err(|_| {
        format!(
            "argument {} is not valid UTF-8 (not shown: it may be a secret)",
            index + 1
        )
    })
}

fn parse() -> Result<Args, String> {
    // `args_os`: `args` panics on an argument that is not UTF-8, printing it before anything here can hide it.
    let mut args = std::env::args_os().skip(1).enumerate();
    let (mut login, mut account, mut secret, mut version) = (None, None, None, None);
    let mut channel = 1;
    let mut create = "Headless".to_owned();
    while let Some((index, flag)) = args.next() {
        let flag = text(index, flag)?;
        let mut value = || match args.next() {
            Some((index, value)) => text(index, value),
            None => Err(format!("{flag} needs a value")),
        };
        match flag.as_str() {
            "--login" => login = Some(value()?.parse().map_err(|e| format!("--login: {e}"))?),
            "--account" => account = Some(value()?),
            "--password" => secret = Some(choose(secret, Secret::Password)?),
            "--code" => secret = Some(choose(secret, Secret::Code)?),
            "--channel" => channel = value()?.parse().map_err(|e| format!("--channel: {e}"))?,
            "--version" => version = Some(value()?),
            "--create" => create = value()?,
            // Not printed: it may be a secret (`--password` and `--code` take no value).
            _ => {
                return Err(format!(
                    "argument {} is not understood (not shown: it may be a secret)",
                    index + 1
                ));
            }
        }
    }
    let login = login.ok_or("--login is required")?;
    let account = account.ok_or("--account is required")?;
    let kind = secret.ok_or("give one of --password and --code")?;
    let value = read_secret()?;
    let (password, code) = match kind {
        Secret::Password => (Some(value), None),
        Secret::Code => (None, Some(value)),
    };
    Ok(Args {
        login,
        account,
        password,
        code,
        channel,
        version,
        create,
    })
}

/// The one secret flag, refusing a second.
fn choose(current: Option<Secret>, wanted: Secret) -> Result<Secret, String> {
    match current {
        None => Ok(wanted),
        Some(_) => Err("give only one of --password and --code".into()),
    }
}

/// The password or launcher code: [`SECRET_VARIABLE`], else the first line of standard input, which must not be a
/// terminal (the secret would be shown as it is typed).
fn read_secret() -> Result<String, String> {
    if let Some(value) = std::env::var_os(SECRET_VARIABLE) {
        return value
            .into_string()
            .map_err(|_| format!("{SECRET_VARIABLE} is not valid UTF-8"));
    }
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Err(format!(
            "set {SECRET_VARIABLE} or pipe the secret to standard input: typed on a terminal it would be shown"
        ));
    }
    let mut line = String::new();
    stdin
        .lock()
        .read_line(&mut line)
        .map_err(|e| format!("reading the secret from standard input: {e}"))?;
    let secret = line.trim_end_matches(['\r', '\n']);
    if secret.is_empty() {
        return Err(format!(
            "no secret: set {SECRET_VARIABLE} or write it on standard input"
        ));
    }
    Ok(secret.to_owned())
}

fn step(what: &str) {
    println!("ok   {what}");
}

async fn run(args: &Args) -> Result<(), String> {
    let fail = |what: &str| {
        let what = what.to_owned();
        move |e: ClientError| format!("{what}: {e}")
    };
    let line = match (&args.password, &args.code) {
        (Some(password), _) => client::password_login(&args.account, password, args.version.as_deref()),
        (None, Some(code)) => client::launcher_login(
            code,
            proto::Region::English,
            args.version.as_deref().unwrap_or("0.9.3.3207"),
        ),
        (None, None) => return Err(USAGE.into()),
    };
    let granted = match client::login(args.login, &line).await.map_err(fail("login"))? {
        LoginAnswer::Granted(granted) => granted,
        other => return Err(format!("login: {other:?}")),
    };
    step(&format!(
        "login: server list with {} channel(s)",
        granted.channels.len()
    ));

    let listed = granted
        .channels
        .iter()
        .find(|c| c.channel == args.channel)
        .ok_or_else(|| format!("no channel {} in the server list", args.channel))?;
    let addr: SocketAddr = format!("{}:{}", listed.addr, listed.port)
        .parse()
        .map_err(|e| format!("channel address: {e}"))?;
    let password = args.password.as_deref().unwrap_or(LAUNCHER_PASSWORD);
    let mut channel = ChannelClient::connect(addr, granted.key, &args.account, password, granted.region)
        .await
        .map_err(fail("channel"))?;
    let mut list = channel.character_list().await.map_err(fail("handshake"))?;
    step(&format!("handshake: {} character(s)", list.len()));

    if list.is_empty() {
        channel
            .send(&format!("Char_NEW {} 0 0 0 0", args.create))
            .await
            .map_err(fail("create"))?;
        list = channel.character_list().await.map_err(fail("create"))?;
        step(&format!("created {}", args.create));
    }
    let slot = list
        .first()
        .and_then(|line| line.split(' ').nth(1))
        .ok_or("no character to select")?
        .to_owned();
    channel.send(&format!("select {slot}")).await.map_err(fail("select"))?;
    let answer = channel.recv().await.map_err(fail("select"))?;
    if answer != "OK" {
        return Err(format!("select: answered {answer}"));
    }
    step(&format!("selected slot {slot}"));
    channel.send("game_start").await.map_err(fail("game_start"))?;
    let (at, speed) = arrive(&mut channel).await?;
    step(&format!(
        "game_start: on map {} at ({}, {}), speed {speed}",
        at.map.get(),
        at.x,
        at.y
    ));
    walk(&mut channel, &at, speed).await?;
    if channel.closed_within(Duration::from_secs(2)).await {
        return Err("the server closed the connection".into());
    }
    step("connection open");
    channel.close().await;
    Ok(())
}

/// How long the world may take to answer.
const WORLD_WAIT: Duration = Duration::from_secs(10);

/// Reads the map join up to the player's own `cond`: where it stands (`at`) and its speed.
async fn arrive(channel: &mut ChannelClient) -> Result<(MapArrival, u8), String> {
    let line = channel
        .wait_for("at", WORLD_WAIT)
        .await
        .map_err(|e| format!("game_start: no `at`: {e}"))?;
    let at: MapArrival = client::decode(&line).map_err(|e| format!("at: {e}"))?;
    let line = channel
        .wait_for("cond", WORLD_WAIT)
        .await
        .map_err(|e| format!("game_start: no `cond`: {e}"))?;
    let cond: Condition = client::decode(&line).map_err(|e| format!("cond: {e}"))?;
    Ok((at, cond.speed))
}

/// Walks onto its own cell (always walkable and in reach: answered `cond`), then far off the map (refused: `tp`
/// back to the same cell), so the live rung sees both answers of the walk check (`docs/spec/world/movement.md` §2).
async fn walk(channel: &mut ChannelClient, at: &MapArrival, speed: u8) -> Result<(), String> {
    channel
        .walk(at.x, at.y, speed)
        .await
        .map_err(|e| format!("walk: {e}"))?;
    channel
        .wait_for("cond", WORLD_WAIT)
        .await
        .map_err(|e| format!("walk: no `cond`: {e}"))?;
    step(&format!("walked onto ({}, {})", at.x, at.y));
    let far = at.x.saturating_add(100);
    channel.walk(far, at.y, speed).await.map_err(|e| format!("walk: {e}"))?;
    let line = channel
        .wait_for("tp", WORLD_WAIT)
        .await
        .map_err(|e| format!("an impossible walk: no `tp`: {e}"))?;
    let back: Teleported = client::decode(&line).map_err(|e| format!("tp: {e}"))?;
    if (back.x, back.y) != (at.x, at.y) {
        return Err(format!(
            "an impossible walk: put back on ({}, {}), not ({}, {})",
            back.x, back.y, at.x, at.y
        ));
    }
    step(&format!(
        "a walk to ({far}, {}) refused: back on ({}, {})",
        at.y, at.x, at.y
    ));
    Ok(())
}

fn main() -> ExitCode {
    let args = match parse() {
        Ok(args) => args,
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("no runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(&args)) {
        Ok(()) => {
            println!("all steps passed");
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("FAIL {error}");
            ExitCode::FAILURE
        }
    }
}
