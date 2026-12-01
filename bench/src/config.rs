//! Command-line configuration and sweep expansion.

use std::path::PathBuf;

use clap::{Args, ValueEnum};
use serde::Serialize;

/// Where table data comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// Arrow record batches held in memory (`MemTable`).
    Memory,
    /// Parquet files on local disk.
    Parquet,
}

/// Which execution engine runs the query.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum EngineKind {
    /// Baseline 1: unmodified DataFusion physical operators.
    Datafusion,
    /// Baseline 2: sub-operators, same algorithms and pipeline boundaries, no optimization.
    Subop,
    /// Baseline 3: sub-operators with optimization.
    SubopOpt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CounterMode {
    /// Use hardware counters when available, otherwise record timing only.
    Auto,
    /// Fail if hardware counters are unavailable.
    On,
    /// Never use hardware counters.
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Compression {
    None,
    Snappy,
    Zstd,
}

impl Compression {
    pub fn name(self) -> &'static str {
        match self {
            Compression::None => "none",
            Compression::Snappy => "snappy",
            Compression::Zstd => "zstd",
        }
    }
}

/// Default locations, relative to the bench crate (not the current directory).
pub const DEFAULT_QUERY_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/queries");
pub const DEFAULT_DATA_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/data");
pub const DEFAULT_RESULTS_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/results");

/// Options shared by `run` and `datagen` for Parquet data.
#[derive(Args, Debug, Clone, Serialize)]
pub struct ParquetArgs {
    /// Parquet compression codec.
    #[arg(long = "parquet-compression", value_enum, default_value = "none")]
    pub compression: Compression,
    /// Maximum rows per Parquet row group.
    #[arg(long = "parquet-row-group-size", default_value_t = 131_072)]
    pub row_group_size: usize,
    /// Directory holding generated Parquet data.
    #[arg(long, default_value = DEFAULT_DATA_DIR)]
    pub data_dir: PathBuf,
}

#[derive(Args, Debug, Clone, Serialize)]
pub struct RunArgs {
    /// TPC-H scale factors (comma separated).
    #[arg(long, value_delimiter = ',', default_value = "0.1")]
    pub sf: Vec<f64>,
    /// Batch sizes in rows (comma separated).
    #[arg(long, value_delimiter = ',', default_value = "256,1024,4096,8192,16384")]
    pub batch_size: Vec<usize>,
    /// Execution threads (comma separated). Also sets target partitions.
    #[arg(long, value_delimiter = ',', default_value = "1")]
    pub threads: Vec<usize>,
    /// Data sources (comma separated).
    #[arg(long, value_enum, value_delimiter = ',', default_value = "memory")]
    pub source: Vec<Source>,
    /// Engines / baselines (comma separated).
    #[arg(long, value_enum, value_delimiter = ',', default_value = "datafusion")]
    pub engine: Vec<EngineKind>,
    /// Queries to run (comma separated): a file stem selects all its variants,
    /// or give an exact variant like `join_fanout[f=2]`. Default: all.
    #[arg(long, value_delimiter = ',')]
    pub queries: Vec<String>,
    /// Override a template parameter's values, e.g. `--param f=16,32`. Repeatable.
    #[arg(long = "param")]
    pub params: Vec<String>,
    /// Directory of `.sql` query files.
    #[arg(long, default_value = DEFAULT_QUERY_DIR)]
    pub query_dir: PathBuf,
    /// Untimed warmup iterations per (point, query, engine).
    #[arg(long, default_value_t = 2)]
    pub warmup: usize,
    /// Timed iterations per (point, query, engine).
    #[arg(long, default_value_t = 5)]
    pub iterations: usize,
    /// Hardware counter collection.
    #[arg(long, value_enum, default_value = "auto")]
    pub counters: CounterMode,
    /// Override the event used for the `llc_misses` column (see `counters --list`).
    #[arg(long)]
    pub llc_event: Option<String>,
    #[command(flatten)]
    pub parquet: ParquetArgs,
    /// Output directory. Default: bench/results/<unix-timestamp>.
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Allow in-memory data at scale factors >= 10.
    #[arg(long)]
    pub force: bool,
}

/// One combination of sweep parameters. Queries and engines run inside each point.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct BenchPoint {
    pub sf: f64,
    pub source: Source,
    pub threads: usize,
    pub batch_size: usize,
}

impl RunArgs {
    /// Expand the list-valued flags into a cartesian sweep. The order
    /// (sf -> source -> threads -> batch size) keeps points that share data
    /// next to each other so generated data can be reused.
    pub fn points(&self) -> Vec<BenchPoint> {
        let mut out = Vec::new();
        for &sf in &self.sf {
            for &source in &self.source {
                for &threads in &self.threads {
                    for &batch_size in &self.batch_size {
                        out.push(BenchPoint { sf, source, threads: threads.max(1), batch_size });
                    }
                }
            }
        }
        out
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.force && self.source.contains(&Source::Memory) {
            if let Some(sf) = self.sf.iter().find(|&&sf| sf >= 10.0) {
                return Err(format!(
                    "in-memory data at sf={sf} will likely exceed RAM; use --source parquet or pass --force"
                ));
            }
        }
        if self.iterations == 0 {
            return Err("--iterations must be at least 1".into());
        }
        if self.batch_size.contains(&0) {
            return Err("--batch-size must be positive".into());
        }
        Ok(())
    }
}
