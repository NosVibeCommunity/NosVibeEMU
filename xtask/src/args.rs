//! Hand-written argument parsing: a handful of commands and flags do not justify `clap`'s compile time.

/// A parsed command line.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Check { affected: bool, base: Option<String> },
    DepsCheck,
    Verify,
    CouncilPrepare { branch: Option<String> },
    Buildtime { check: bool },
}

pub const USAGE: &str = "\
usage: cargo xtask <command>

  check [--affected [--base <ref>]]  fmt, clippy, deps-check, deny, hakari, tests; with --affected only the crates
                                     changed since the merge base with <ref> (default origin/dev, else dev) and
                                     their dependents
  deps-check                         the crate graph and lint policy of docs/architecture/crate-graph.md
  verify                             the verification ladder; writes the evidence block to target/evidence.md
  council prepare [<branch>]         the reviewer packet for <branch> (default: the current branch) against dev
  buildtime [--check]                measures build times into target/buildtime.json; --check enforces
                                     xtask/budgets.json
";

pub fn parse(args: &[String]) -> crate::Result<Command> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let command = match words.as_slice() {
        [] | ["help" | "--help" | "-h"] => Command::Help,
        ["check", rest @ ..] => parse_check(rest)?,
        ["deps-check"] => Command::DepsCheck,
        ["verify"] => Command::Verify,
        ["council", "prepare"] => Command::CouncilPrepare { branch: None },
        ["council", "prepare", branch] if !branch.starts_with('-') => Command::CouncilPrepare {
            branch: Some((*branch).to_owned()),
        },
        ["buildtime"] => Command::Buildtime { check: false },
        ["buildtime", "--check"] => Command::Buildtime { check: true },
        _ => return Err(format!("unknown arguments `{}`\n{USAGE}", words.join(" "))),
    };
    Ok(command)
}

fn parse_check(rest: &[&str]) -> crate::Result<Command> {
    let (mut affected, mut base) = (false, None);
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match *word {
            "--affected" => affected = true,
            "--base" => match words.next() {
                Some(value) if !value.starts_with('-') => base = Some((*value).to_owned()),
                _ => return Err("`--base` needs a git ref".to_owned()),
            },
            other => return Err(format!("unknown flag `{other}` for `check`\n{USAGE}")),
        }
    }
    if base.is_some() && !affected {
        return Err("`--base` only makes sense with `--affected`".to_owned());
    }
    Ok(Command::Check { affected, base })
}
