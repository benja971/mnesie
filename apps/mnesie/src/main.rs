mod agent;
mod ai;
mod audio;
mod binary;
mod config;
mod confine;
mod detail_derive;
#[cfg(test)]
#[allow(clippy::expect_used)]
mod fake_binary;
mod former_name;
mod frames;
mod inference;
mod language;
mod local_derive;
mod model;
mod profile_derive;
mod relay;
mod remote_derive;
mod resource;
mod transcribe;
mod unique_id;
mod web;

use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().collect();
    let result = match arguments.get(1).and_then(|argument| argument.to_str()) {
        Some("_local-derive") => local_derive::run(arguments.into_iter().skip(1).collect()),
        Some("_remote-derive") => remote_derive::run(arguments.into_iter().skip(1).collect()),
        // Ne lit ni n'écrit rien : inutile de reprendre l'ancienne bibliothèque.
        Some("--version" | "-V" | "--help" | "-h") => agent::run(arguments),
        Some("--download-model") => former_name::adopt().and_then(|()| model::download()),
        _ => former_name::adopt().and_then(|()| agent::run(arguments)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}
