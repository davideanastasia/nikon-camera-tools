// SPDX-License-Identifier: MIT OR Apache-2.0

use std::path::PathBuf;

use clap::Parser;
use nikon_app::{App, Command};
use nikon_models::ProfileRegistry;

#[derive(Debug, Parser)]
#[command(name = "nikon-cli", version, about = "Generic Nikon service tool")]
struct Cli {
    #[command(subcommand)]
    command: Command,
    #[arg(long, global = true, default_value = "profiles")]
    profiles: PathBuf,
    #[arg(long, global = true)]
    json: bool,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().without_time().init();
    let cli = Cli::parse();
    let registry = ProfileRegistry::load_dir(&cli.profiles)?;
    let app = App::new(registry);

    if cli.json {
        let output = serde_json::to_string_pretty(&app.execute(cli.command)?)?;
        println!("{output}");
    } else {
        for line in app.execute(cli.command)? {
            println!("{line}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_covers_every_command() {
        let command = Cli::command();
        let subcommands = command
            .get_subcommands()
            .filter(|subcommand| subcommand.get_name() != "help")
            .count();
        assert_eq!(
            subcommands,
            App::commands().len(),
            "every nikon_app::Command must have a CLI subcommand"
        );
    }
}
