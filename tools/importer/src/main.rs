//! Importer: reads a user's own client files and writes them in the content format. `importer help` lists the
//! commands.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    importer::cli::run(&args)
}
