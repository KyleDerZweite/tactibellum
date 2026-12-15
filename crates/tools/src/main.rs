//! Native tools for rebuilding the catalog and training the outcome model.

mod catalog;
mod eval_coach;
mod eval_corpus;
mod eval_latency;
mod eval_perf;
mod eval_sim;
mod eval_whatifs;
mod export;
mod local_corpus;
mod tournament;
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
    /// Read Lab openings from stdin and write one simultaneous payoff matrix per line.
    PayoffMatrices,
    /// Benchmark projected 2386 decisions with a fixed hypothetical budget.
    EvalCoach {
        input: PathBuf,
        #[arg(long, default_value_t = 12)]
        limit: usize,
        #[arg(long)]
        self_play: bool,
        /// Verify identical decisions with one worker, four workers and a warm cache.
        #[arg(long)]
        benchmark: bool,
        /// Sample the first board of each specified round number.
        #[arg(long, value_delimiter = ',')]
        rounds: Vec<u32>,
    },
    /// Compare fast and detailed fights over a gzip JSONL corpus.
    EvalCorpus {
        input: PathBuf,
        /// Write deterministic fight/v1 fixtures instead of timing rows.
        #[arg(long)]
        references: bool,
        /// Evaluate only this many source rows, in archive order.
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 4)]
        workers: usize,
    },
    /// Write anonymized replay rounds to a new gzip JSONL file.
    ExportRounds {
        replay_dir: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        salt_file: PathBuf,
    },
    /// Import the historical 2340 tournament archive and benchmark pre-deployment signals.
    ImportTournaments {
        /// Pinned mechcore-replay GitHub source archive (.tar.gz).
        archive: PathBuf,
        /// New local JSONL dataset, one played round per line.
        #[arg(long)]
        out: PathBuf,
        /// Local salt file for stable battle pseudonyms (at least 16 bytes).
        #[arg(long)]
        salt_file: PathBuf,
    },
    /// Train a baseline outcome model from a directory of build-compatible replays.
    TrainSurrogate {
        replay_dir: PathBuf,
        #[arg(long, default_value = "target/surrogate-candidate.json")]
        out: PathBuf,
        /// Compare linear, MLP and GBDT models on match-grouped 5-fold CV without writing a checkpoint.
        #[arg(long)]
        benchmark: bool,
    },
    /// Measure Live and Coach latency on synthetic 40 and 60 squad boards.
    EvalLatency {
        /// Board sizes in total squads, split across both sides.
        #[arg(long, value_delimiter = ',', default_value = "40,60")]
        squads: Vec<usize>,
        /// Timed iterations per surface and board size.
        #[arg(long, default_value_t = 3)]
        iters: usize,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Measure how often the fight simulator predicts the recorded round winner.
    EvalSim { replay_dir: PathBuf },
    /// Measure end-to-end latency of app operations (replay parse, hydration, Analytics open, Match open, sim).
    EvalPerf {
        /// Directory of .grbr replays (defaults to fixtures/replays).
        #[arg(long, default_value = "fixtures/replays")]
        replay_dir: PathBuf,
        /// Target corpus size (replays are cycled to simulate a realistic library size).
        #[arg(long, default_value_t = 40)]
        corpus_size: usize,
        /// Number of timed iterations per metric.
        #[arg(long, default_value_t = 5)]
        iters: usize,
        /// Optional path to write JSON results.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Optional path to a baseline JSON file to compare against.
        #[arg(long)]
        baseline: Option<PathBuf>,
    },
    /// Score top counter purchases per decided round against the simulator (Simulator batch).
    EvalWhatifs { replay_dir: PathBuf },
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
        Command::PayoffMatrices => eval_coach::matrices(),
        Command::EvalCoach {
            input,
            limit,
            self_play,
            benchmark,
            rounds,
        } => eval_coach::run(&input, limit, self_play, benchmark, &rounds),
        Command::EvalCorpus {
            input,
            out,
            workers,
            references,
            limit,
        } => eval_corpus::run(&input, &out, workers, references, limit),
        Command::ExportRounds {
            replay_dir,
            out,
            salt_file,
        } => local_corpus::run(&replay_dir, &out, &salt_file),
        Command::ImportTournaments {
            archive,
            out,
            salt_file,
        } => tournament::run(&archive, &out, &salt_file),
        Command::TrainSurrogate {
            replay_dir,
            out,
            benchmark,
        } => train_surrogate::run(&replay_dir, &out, benchmark),
        Command::EvalSim { replay_dir } => eval_sim::run(&replay_dir),
        Command::EvalLatency { squads, iters, out } => {
            eval_latency::run(&squads, iters, out.as_deref())
        }
        Command::EvalPerf {
            replay_dir,
            corpus_size,
            iters,
            out,
            baseline,
        } => eval_perf::run(
            &replay_dir,
            corpus_size,
            iters,
            out.as_deref(),
            baseline.as_deref(),
        ),
        Command::EvalWhatifs { replay_dir } => eval_whatifs::run(&replay_dir),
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
