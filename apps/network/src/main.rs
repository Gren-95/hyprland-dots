//! dots-net: NetworkManager client and secret agent for the Hyprland dots.

mod agent;
mod changes;
mod commands;
mod networks;
mod nm;
mod protocol;
mod serve;
mod tailscale;

use std::fmt::Display;
use std::process::ExitCode;

use commands::Joins;
use protocol::{Command, Event, event_line, parse_command};
use tokio::io::BufReader;

/// `dots-net state`: connects, prints one snapshot as an event line, and exits.
async fn print_state() -> zbus::Result<()> {
    let nm = nm::connect().await?;
    println!("{}", event_line(&Event::State(nm.snapshot().await)));
    Ok(())
}

/// `dots-net cmd '<json>'`: runs one command as `serve` would and prints its result as an event line. For trying
/// commands by hand; a password given here shows in the process list.
async fn print_result(command: Command) -> zbus::Result<()> {
    let nm = nm::connect().await?;
    println!("{}", event_line(&commands::run(&nm, command, &Joins::default()).await));
    Ok(())
}

fn run<E: Display>(task: impl Future<Output = Result<(), E>>) -> ExitCode {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a tokio runtime starts");
    let outcome = runtime.block_on(task);
    // Dropping the runtime would wait for its blocking threads, and `serve`'s stdin read sits on one until a line
    // or EOF comes: a serve that failed with stdin still open would never exit, and Quickshell would not restart it.
    runtime.shutdown_background();
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("dots-net: {error}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") => {
            println!("dots-net {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("serve") => run(serve::serve(BufReader::new(tokio::io::stdin()), tokio::io::stdout())),
        Some("state") => run(print_state()),
        Some("cmd") => match args.get(1).map(|line| parse_command(line)) {
            Some(Ok(command)) => run(print_result(command)),
            Some(Err(error)) => {
                eprintln!("dots-net: {error}");
                ExitCode::FAILURE
            }
            None => {
                eprintln!("usage: dots-net cmd '<json>'");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("usage: dots-net [--version | serve]");
            ExitCode::FAILURE
        }
    }
}
