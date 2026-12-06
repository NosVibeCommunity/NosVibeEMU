//! Damage lab: a command-line tool over `rules` to explain a computed hit, check formulas against recorded
//! evidence and compare candidate formulas (`docs/spec/combat/damage.md` §8).

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use content::Formula;
use damage_lab::case::Observation;
use damage_lab::{calc, check, coverage, explain};

const USAGE: &str = "\
damage-lab <command> [options]

  check [--evidence <dir>] [--formula <formula.toml>] [--quiet]
      replay every observation; fails when a `game` observation is not explained;
      --quiet prints only the observations not explained and the counts
  coverage [--evidence <dir>] [--all]
      the decode rows the observations touch, and the combat rows none touches
  explain [<observation.json>] [--formula <formula.toml>]
      the stages of an observation's least hit (JSON from the file or stdin)
  eval [--formula <formula.toml>]
      JSON in (an observation or a list), JSON out (least, most, intermediates)
  calc [--evidence <dir>] [--offline] [--write]
      the calculator observations' answers, from the cache or asked (one request per 5 s);
      --write records them in the files

Defaults: --evidence evidence/combat, --formula synthetic-content/formula.toml (the code's defaults without it).";

struct Options {
    evidence: PathBuf,
    formula: Option<PathBuf>,
    flags: Vec<String>,
    positional: Vec<String>,
}

fn options(args: &[String]) -> Result<Options, String> {
    let mut out = Options {
        evidence: PathBuf::from("evidence/combat"),
        formula: None,
        flags: Vec::new(),
        positional: Vec::new(),
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--evidence" => out.evidence = args.next().ok_or("--evidence needs a folder")?.into(),
            "--formula" => out.formula = Some(args.next().ok_or("--formula needs a file")?.into()),
            flag if flag.starts_with("--") => out.flags.push(flag.to_owned()),
            other => out.positional.push(other.to_owned()),
        }
    }
    Ok(out)
}

fn formula(options: &Options) -> Result<Formula, String> {
    match &options.formula {
        Some(path) => check::read_formula(path),
        None => {
            let default = Path::new("synthetic-content/formula.toml");
            if default.exists() {
                check::read_formula(default)
            } else {
                Ok(Formula::default())
            }
        }
    }
}

fn read_json(options: &Options) -> Result<serde_json::Value, String> {
    let text = match options.positional.first() {
        Some(path) => std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?,
        None => {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text).map_err(|e| e.to_string())?;
            text
        }
    };
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn run(command: &str, options: &Options) -> Result<bool, String> {
    match command {
        "check" => {
            let files = check::evidence_files(&options.evidence)?;
            let candidates = check::read_candidates(&options.evidence.join("candidates.toml"))?;
            let quiet = options.flags.iter().any(|f| f == "--quiet");
            let (report, ok) = check::report(&files, &formula(options)?, &candidates, quiet);
            print!("{report}");
            Ok(ok)
        }
        "coverage" => {
            let files = check::evidence_files(&options.evidence)?;
            print!(
                "{}",
                coverage::report(&files, options.flags.iter().any(|f| f == "--all"))?
            );
            Ok(true)
        }
        "explain" => {
            let observation: Observation = serde_json::from_value(read_json(options)?).map_err(|e| e.to_string())?;
            print!("{}", explain::explain(&observation, &formula(options)?)?);
            Ok(true)
        }
        "eval" => {
            let formula = formula(options)?;
            let value = read_json(options)?;
            let one = |value: serde_json::Value| -> Result<serde_json::Value, String> {
                let observation: Observation = serde_json::from_value(value).map_err(|e| e.to_string())?;
                Ok(explain::eval(&observation, &formula))
            };
            let answer = match value {
                serde_json::Value::Array(items) => {
                    serde_json::Value::Array(items.into_iter().map(one).collect::<Result<_, _>>()?)
                }
                single => one(single)?,
            };
            println!("{answer}");
            Ok(true)
        }
        "calc" => {
            let files = check::evidence_files(&options.evidence)?;
            let flag = |name: &str| options.flags.iter().any(|f| f == name);
            calc::run(&files, !flag("--offline"), flag("--write"))?;
            Ok(true)
        }
        _ => Err(USAGE.to_owned()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let result = options(rest).and_then(|options| run(command, &options));
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("damage-lab: a `game` observation is not explained, or an observation cannot run");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("damage-lab: {error}");
            ExitCode::from(2)
        }
    }
}
