//! `hived` binary. Wave 1 only reports the version and exits with code 2 otherwise.

use std::process::ExitCode;

const USAGE: &str = "\
hived — hive daemon

usage: hived [--version] [--help]

The daemon is not implemented yet (plan T6).";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!("hived {}", hive_core::VERSION);
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    eprintln!("hived: not implemented (T6)");
    ExitCode::from(2)
}
