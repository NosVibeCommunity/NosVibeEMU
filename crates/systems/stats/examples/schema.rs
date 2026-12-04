//! Writes the generated part of `docs/spec/stats/api.md` (every name of `stats.schema`); with `--check`, only says
//! whether the committed spec is current (exit 1 when stale).

use std::path::Path;
use std::process::ExitCode;

use system_stats::api::{DOCUMENT, schema_table, splice};

#[allow(
    clippy::disallowed_methods,
    reason = "a spec tool run by hand, not game code: it reads and writes the spec file"
)]
fn main() -> ExitCode {
    let check = std::env::args().nth(1).as_deref() == Some("--check");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(DOCUMENT);
    let document = match std::fs::read_to_string(&path) {
        Ok(document) => document,
        Err(error) => {
            eprintln!("schema: cannot read {}: {error}", path.display());
            return ExitCode::from(2);
        }
    };
    let Some(current) = splice(&document, &schema_table()) else {
        eprintln!("schema: {DOCUMENT} has no generated part (its markers are missing)");
        return ExitCode::from(2);
    };
    if check {
        if current == document {
            println!("schema: {DOCUMENT} is current");
            return ExitCode::SUCCESS;
        }
        eprintln!("schema: {DOCUMENT} is stale (run `cargo run -p system-stats --example schema`)");
        return ExitCode::FAILURE;
    }
    if let Err(error) = std::fs::write(&path, current) {
        eprintln!("schema: cannot write {}: {error}", path.display());
        return ExitCode::from(2);
    }
    println!("schema: wrote {DOCUMENT}");
    ExitCode::SUCCESS
}
