//! The workspace's task runner: `cargo xtask <command>`. Everything happens in the library.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(message) = xtask::run(&args) {
        eprintln!("xtask: {message}");
        std::process::exit(1);
    }
}
