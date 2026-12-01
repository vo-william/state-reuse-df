//! Benchmark harness for comparing DataFusion against declarative
//! sub-operators. See `bench/README.md`.

mod config;
mod counters;
mod data;
mod engine;
mod metrics;
mod queries;
mod report;
mod runner;

use clap::{Parser, Subcommand};

use config::{ParquetArgs, RunArgs};

#[derive(Parser)]
#[command(name = "subop-bench", about = "Benchmark harness for sub-operator execution baselines")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run a benchmark sweep.
    Run(RunArgs),
    /// Generate Parquet TPC-H data ahead of time (`run` also does this on demand).
    Datagen {
        /// Scale factors (comma separated).
        #[arg(long, value_delimiter = ',', default_value = "0.1")]
        sf: Vec<f64>,
        #[command(flatten)]
        parquet: ParquetArgs,
    },
    /// Check hardware counter support, or list the available events.
    Counters {
        /// List every event the platform exposes.
        #[arg(long)]
        list: bool,
        /// Event to try for the LLC column (macOS only).
        #[arg(long)]
        llc_event: Option<String>,
    },
}

fn main() {
    let result = match Cli::parse().command {
        Command::Run(args) => runner::run(args),
        Command::Datagen { sf, parquet } => sf
            .iter()
            .try_for_each(|&sf| data::generate_parquet(&parquet, sf).map(|dir| eprintln!("ready: {}", dir.display())))
            .map_err(Into::into),
        Command::Counters { list, llc_event } => counters_cmd(list, llc_event.as_deref()),
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn counters_cmd(list: bool, llc_event: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    if list {
        for (name, desc) in counters::list_events()? {
            println!("{name:<40} {desc}");
        }
        return Ok(());
    }
    let mut c = counters::open(llc_event)?;
    println!("{}", serde_json::to_string_pretty(c.info())?);
    // Quick self-test: count a known loop.
    c.start();
    let mut x = 0u64;
    for i in 0..10_000_000u64 {
        x = std::hint::black_box(x.wrapping_add(i));
    }
    let s = c.stop();
    println!("self-test (10M-iteration loop): {s:?}");
    Ok(())
}
