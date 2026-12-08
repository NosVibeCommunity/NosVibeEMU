//! Importer: turns the client's files into the game data's generated part, and unpacks the client's archives.
//! `importer help` lists the commands.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    importer::cli::run(&args)
}
