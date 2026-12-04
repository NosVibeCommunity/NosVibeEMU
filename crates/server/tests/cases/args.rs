//! The command line.

use persistence::Role;
use server::commands::{Command, DEFAULT_CONFIG, parse_args};
use std::path::PathBuf;

fn parse(line: &str) -> Result<Command, server::commands::UsageError> {
    parse_args(line.split_whitespace().map(str::to_owned))
}

#[test]
fn run_is_the_default() {
    let default = Command::Run {
        config: PathBuf::from(DEFAULT_CONFIG),
    };
    assert_eq!(parse(""), Ok(default.clone()));
    assert_eq!(parse("run"), Ok(default));
    assert_eq!(
        parse("run --config dev.toml"),
        Ok(Command::Run {
            config: "dev.toml".into()
        })
    );
}

#[test]
fn accounts_and_tokens() {
    assert_eq!(
        parse("account create alice --role trial-gm --config x.toml"),
        Ok(Command::CreateAccount {
            config: "x.toml".into(),
            name: "alice".into(),
            role: Role::TrialGameMaster,
        })
    );
    assert_eq!(
        parse("token issue alice"),
        Ok(Command::IssueToken {
            config: DEFAULT_CONFIG.into(),
            name: "alice".into(),
        })
    );
}

#[test]
fn anything_else_is_a_usage_error() {
    assert!(parse("account create").is_err());
    assert!(parse("account create alice --role king").is_err());
    assert!(parse("start").is_err());
    assert!(parse("--verbose").is_err());
    assert_eq!(parse("--help"), Ok(Command::Help));
}

/// `help` is a command only in command position: after `account create` it is a name. Council round 3.
#[test]
fn help_is_a_name_outside_command_position() {
    assert_eq!(parse("help"), Ok(Command::Help));
    assert_eq!(parse("account create --help"), Ok(Command::Help));
    assert_eq!(
        parse("account create help"),
        Ok(Command::CreateAccount {
            config: DEFAULT_CONFIG.into(),
            name: "help".into(),
            role: Role::Player,
        })
    );
    assert_eq!(
        parse("token issue help --config x.toml"),
        Ok(Command::IssueToken {
            config: "x.toml".into(),
            name: "help".into(),
        })
    );
}

/// After `--` every argument is a word, so a name may start with `-`. Council round 3.
#[test]
fn double_dash_ends_the_options() {
    assert_eq!(
        parse("account create --role gm --config x.toml -- --bob"),
        Ok(Command::CreateAccount {
            config: "x.toml".into(),
            name: "--bob".into(),
            role: Role::GameMaster,
        })
    );
    assert_eq!(
        parse("token issue -- -h"),
        Ok(Command::IssueToken {
            config: DEFAULT_CONFIG.into(),
            name: "-h".into(),
        })
    );
    assert_eq!(
        parse("account -- create --help"),
        Ok(Command::CreateAccount {
            config: DEFAULT_CONFIG.into(),
            name: "--help".into(),
            role: Role::Player,
        })
    );
    // A single dash is an option-like word and needs `--` too.
    assert!(parse("token issue -x").is_err());
    assert!(parse("account create -- alice bob").is_err());
}

#[test]
fn control_runs_a_command_with_json_arguments() {
    assert_eq!(
        parse("control"),
        Ok(Command::Control {
            config: DEFAULT_CONFIG.into(),
            command: None,
            arguments: None,
        })
    );
    assert_eq!(
        parse(r#"control player.inspect {"player":"alice"} --config dev.toml"#),
        Ok(Command::Control {
            config: "dev.toml".into(),
            command: Some("player.inspect".into()),
            arguments: Some(r#"{"player":"alice"}"#.into()),
        })
    );
    assert!(parse("control players.list {} extra").is_err());
}
