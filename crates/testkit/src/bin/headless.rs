//! The live rung: runs the headless client through the whole lobby of a running server.
//!
//! ```text
//! cargo run -p testkit --bin headless -- --login 127.0.0.1:4000 --account alice --password secret
//! cargo run -p testkit --bin headless -- --login 127.0.0.1:4000 --account alice --code <launcher code>
//! ```
//!
//! It signs in, enters a channel, creates a character when the account has none, selects the first one, sends
//! `game_start` and checks the connection stays open. Each step is printed; the exit code is 0 when all passed.
//! `docs/spec/connection/sessions.md`, "Live check", lists what only the real client can check.

use packets::handshake::LAUNCHER_PASSWORD;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;
use testkit::client::{self, ChannelClient, ClientError, LoginAnswer};

struct Args {
    login: SocketAddr,
    account: String,
    password: Option<String>,
    code: Option<String>,
    channel: u8,
    version: Option<String>,
    create: String,
}

const USAGE: &str = "usage: headless --login <addr:port> --account <name> (--password <password> | --code <launcher code>) \
                     [--channel <n>] [--version <client version>] [--create <new character name>]";

fn parse() -> Result<Args, String> {
    let mut args = std::env::args().skip(1);
    let (mut login, mut account, mut password, mut code, mut version) = (None, None, None, None, None);
    let mut channel = 1;
    let mut create = "Headless".to_owned();
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--login" => login = Some(value()?.parse().map_err(|e| format!("--login: {e}"))?),
            "--account" => account = Some(value()?),
            "--password" => password = Some(value()?),
            "--code" => code = Some(value()?),
            "--channel" => channel = value()?.parse().map_err(|e| format!("--channel: {e}"))?,
            "--version" => version = Some(value()?),
            "--create" => create = value()?,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let login = login.ok_or("--login is required")?;
    let account = account.ok_or("--account is required")?;
    if password.is_none() == code.is_none() {
        return Err("give one of --password and --code".into());
    }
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
    if channel.closed_within(Duration::from_secs(2)).await {
        return Err("game_start: the server closed the connection".into());
    }
    step("game_start: handed over, connection open");
    channel.close().await;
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
