//! `hive-cli` binary. Wave 1 only accepts the future subcommands and exits with code 2.

use std::process::ExitCode;

const USAGE: &str = "\
hive-cli — hive command line client

usage: hive-cli <command>
       hive-cli --version
       hive-cli --help

commands:
  status   show daemon status
  up       start the daemon
  down     stop the daemon
  doctor   run diagnostics

The client is not implemented yet (plan T7).";

const SUBCOMMANDS: [&str; 4] = ["status", "up", "down", "doctor"];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!("hive-cli {}", hive_core::VERSION);
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }

    match args.first().map(String::as_str) {
        Some(command) if SUBCOMMANDS.contains(&command) => {
            eprintln!("hive-cli: `{command}`: not implemented (T7)");
            ExitCode::from(2)
        }
        Some(command) => {
            eprintln!("hive-cli: unknown command `{command}`");
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        None => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
