use kards_match_core::{pvp_replay, run_bridge, ClientData};
use std::{ffi::OsString, path::Path};

const USAGE: &str = "Usage: kards-core replay <directory> [--trace-weather] | afk-bridge";

fn replay(directory: &Path, trace_weather: bool) -> Result<(), String> {
    let directory = directory.to_path_buf();
    std::thread::Builder::new()
        .name("replay".into())
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            pvp_replay::run(
                &ClientData::from_env(),
                &directory,
                usize::MAX,
                trace_weather,
            )
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "replay worker panicked".to_string())?
}

fn run(args: &[OsString]) -> Result<(), String> {
    match args {
        [command] if command == "afk-bridge" || command == "--afk-bridge" => run_bridge(),
        [command, directory] if command == "replay" => replay(Path::new(directory), false),
        [command, directory, flag] if command == "replay" && flag == "--trace-weather" => {
            replay(Path::new(directory), true)
        }
        [] => {
            println!("{USAGE}");
            Ok(())
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match run(&args) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
