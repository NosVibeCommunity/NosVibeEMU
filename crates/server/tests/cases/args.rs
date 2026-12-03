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
