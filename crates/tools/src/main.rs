//! Native tools for rebuilding the catalog and training the outcome model.

mod catalog;
mod export;
mod train_surrogate;

use clap::{Parser, Subcommand};
use std::path::PathBuf;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Debug, Parser)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Train a baseline outcome model from a directory of build-compatible replays.
    TrainSurrogate {
        replay_dir: PathBuf,
        #[arg(long, default_value = "data/models/surrogate-baseline.json")]
        out: PathBuf,
    },
    /// Build the patch catalog and unit reference from an export.
    Catalog {
        #[arg(long)]
        export: PathBuf,
        #[arg(long)]
        previous: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        reference_out: PathBuf,
    },
    /// Extract configuration objects from an installed game.
    Export {
        #[arg(long)]
        game: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        assetripper: Option<PathBuf>,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::TrainSurrogate { replay_dir, out } => train_surrogate::run(&replay_dir, &out),
        Command::Catalog {
            export,
            previous,
            out,
            reference_out,
        } => catalog::run(&export, &previous, &out, &reference_out),
        Command::Export {
            game,
            out,
            assetripper,
        } => export::run(&game, &out, assetripper),
    }
}
