//! `hived` binary: starts the hive daemon, see spec §4 and plan T6.

use std::path::PathBuf;
use std::process::ExitCode;

use hive_daemon::{run, DaemonOptions};

const USAGE: &str = "\
hived — hive daemon

usage: hived [--socket <path>] [--db <path>]
       hived --version
       hived --help

options:
  --socket <path>   unix socket path (default $XDG_RUNTIME_DIR/hive/hived.sock)
  --db <path>       database path (default ~/.local/share/hive/hive.db)";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut options = DaemonOptions::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--version" | "-V" => {
                println!("hived {}", hive_core::VERSION);
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--socket" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("hived: --socket needs a path");
                    return ExitCode::from(2);
                };
                options.socket_path = Some(PathBuf::from(value));
            }
            "--db" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("hived: --db needs a path");
                    return ExitCode::from(2);
                };
                options.db_path = Some(PathBuf::from(value));
            }
            other => {
                eprintln!("hived: unknown argument `{other}`");
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }

    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("hived: {err}");
            ExitCode::from(1)
        }
    }
}
