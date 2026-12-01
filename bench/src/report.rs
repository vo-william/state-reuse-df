//! Result files: runs.csv, operators.csv, summary.csv, env.json.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

use crate::config::{BenchPoint, RunArgs};
use crate::counters::{CounterInfo, CounterSample};
use crate::metrics::{Derived, OperatorStats};
use crate::queries::Query;

/// Fields identifying one (point, query, engine) measurement series.
#[derive(Debug, Clone, Serialize)]
pub struct Key {
    /// Query file stem.
    pub query: String,
    /// Template parameters, e.g. `f=4` (empty for plain queries).
    pub params: String,
    pub engine: &'static str,
    pub sf: f64,
    pub source: &'static str,
    pub threads: usize,
    pub batch_size: usize,
    /// Parquet codec, or empty for in-memory data.
    pub compression: &'static str,
}

impl Key {
    pub fn new(query: &Query, engine: &'static str, p: &BenchPoint, args: &RunArgs) -> Key {
        use crate::config::Source;
        Key {
            query: query.stem.clone(),
            params: query.params.clone(),
            engine,
            sf: p.sf,
            source: match p.source {
                Source::Memory => "memory",
                Source::Parquet => "parquet",
            },
            threads: p.threads,
            batch_size: p.batch_size,
            compression: match p.source {
                Source::Memory => "",
                Source::Parquet => args.parquet.compression.name(),
            },
        }
    }

    /// `stem` or `stem[params]`, for progress output.
    pub fn name(&self) -> String {
        if self.params.is_empty() { self.query.clone() } else { format!("{}[{}]", self.query, self.params) }
    }

    fn group(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            self.query, self.params, self.engine, self.sf, self.source, self.threads, self.batch_size, self.compression
        )
    }
}

/// One row of runs.csv: a single timed iteration (or a skipped/failed series).
#[derive(Debug, Clone, Serialize)]
struct RunRow<'a> {
    query: &'a str,
    params: &'a str,
    engine: &'a str,
    sf: f64,
    source: &'a str,
    threads: usize,
    batch_size: usize,
    compression: &'a str,
    iteration: Option<usize>,
    status: &'a str,
    message: &'a str,
    plan_ns: Option<u64>,
    latency_ns: Option<u64>,
    output_rows: Option<usize>,
    input_rows: Option<usize>,
    cycles: Option<u64>,
    instructions: Option<u64>,
    l1d_misses: Option<u64>,
    llc_misses: Option<u64>,
    rows_per_sec: Option<f64>,
    cycles_per_row: Option<f64>,
    instr_per_row: Option<f64>,
    ipc: Option<f64>,
    l1d_misses_per_krow: Option<f64>,
    llc_misses_per_krow: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
struct OperatorRow<'a> {
    query: &'a str,
    params: &'a str,
    engine: &'a str,
    sf: f64,
    source: &'a str,
    threads: usize,
    batch_size: usize,
    compression: &'a str,
    op_index: usize,
    depth: usize,
    op_name: &'a str,
    input_rows: Option<usize>,
    output_rows: Option<usize>,
    elapsed_compute_ns: Option<usize>,
    op_rows_per_sec: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
struct SummaryRow {
    query: String,
    params: String,
    engine: &'static str,
    sf: f64,
    source: &'static str,
    threads: usize,
    batch_size: usize,
    compression: &'static str,
    n: usize,
    latency_ms_min: f64,
    latency_ms_median: f64,
    latency_ms_p95: f64,
    latency_ms_mean: f64,
    latency_ms_stddev: f64,
    /// Relative standard deviation (stddev / mean), to spot noisy points.
    latency_rsd: f64,
    input_rows: Option<usize>,
    rows_per_sec_median: Option<f64>,
    cycles_per_row_median: Option<f64>,
    instr_per_row_median: Option<f64>,
    ipc_median: Option<f64>,
    l1d_misses_per_krow_median: Option<f64>,
    llc_misses_per_krow_median: Option<f64>,
}

/// One measured iteration, kept for the summary.
pub struct Measurement {
    pub latency_ns: u64,
    pub input_rows: Option<usize>,
    pub derived: Derived,
}

pub struct Report {
    dir: PathBuf,
    runs: csv::Writer<File>,
    operators: csv::Writer<File>,
    series: BTreeMap<String, (Key, Vec<Measurement>)>,
}

impl Report {
    pub fn create(dir: &Path) -> std::io::Result<Report> {
        fs::create_dir_all(dir)?;
        Ok(Report {
            dir: dir.to_path_buf(),
            runs: csv::Writer::from_path(dir.join("runs.csv"))?,
            operators: csv::Writer::from_path(dir.join("operators.csv"))?,
            series: BTreeMap::new(),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_ok(
        &mut self,
        key: &Key,
        iteration: usize,
        plan_ns: u64,
        latency_ns: u64,
        output_rows: usize,
        input_rows: Option<usize>,
        c: &CounterSample,
        d: &Derived,
    ) -> csv::Result<()> {
        self.runs.serialize(RunRow {
            iteration: Some(iteration),
            status: "ok",
            message: "",
            plan_ns: Some(plan_ns),
            latency_ns: Some(latency_ns),
            output_rows: Some(output_rows),
            input_rows,
            cycles: c.cycles,
            instructions: c.instructions,
            l1d_misses: c.l1d_misses,
            llc_misses: c.llc_misses,
            rows_per_sec: d.rows_per_sec,
            cycles_per_row: d.cycles_per_row,
            instr_per_row: d.instr_per_row,
            ipc: d.ipc,
            l1d_misses_per_krow: d.l1d_misses_per_krow,
            llc_misses_per_krow: d.llc_misses_per_krow,
            ..empty_row(key)
        })?;
        self.series
            .entry(key.group())
            .or_insert_with(|| (key.clone(), Vec::new()))
            .1
            .push(Measurement { latency_ns, input_rows, derived: *d });
        Ok(())
    }

    /// Record a series that didn't run: `status` is "skipped" or "error".
    pub fn record_status(&mut self, key: &Key, status: &str, message: &str) -> csv::Result<()> {
        self.runs.serialize(RunRow { status, message, ..empty_row(key) })
    }

    pub fn record_operators(&mut self, key: &Key, ops: &[OperatorStats]) -> csv::Result<()> {
        for op in ops {
            self.operators.serialize(OperatorRow {
                query: &key.query,
                params: &key.params,
                engine: key.engine,
                sf: key.sf,
                source: key.source,
                threads: key.threads,
                batch_size: key.batch_size,
                compression: key.compression,
                op_index: op.op_index,
                depth: op.depth,
                op_name: &op.op_name,
                input_rows: op.input_rows,
                output_rows: op.output_rows,
                elapsed_compute_ns: op.elapsed_compute_ns,
                op_rows_per_sec: op.op_rows_per_sec,
            })?;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> std::io::Result<()> {
        self.runs.flush()?;
        self.operators.flush()
    }

    /// Write summary.csv. Returns the summary latency (median, ms) per series
    /// for printing.
    pub fn finish(mut self) -> csv::Result<()> {
        self.flush()?;
        let mut w = csv::Writer::from_path(self.dir.join("summary.csv"))?;
        for (key, ms) in self.series.values() {
            let mut lat: Vec<f64> = ms.iter().map(|m| m.latency_ns as f64 / 1e6).collect();
            lat.sort_by(f64::total_cmp);
            let n = lat.len();
            let mean = lat.iter().sum::<f64>() / n as f64;
            let var = lat.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n.max(2) - 1) as f64;
            let med = |f: fn(&Derived) -> Option<f64>| median(ms.iter().filter_map(|m| f(&m.derived)).collect());
            w.serialize(SummaryRow {
                query: key.query.clone(),
                params: key.params.clone(),
                engine: key.engine,
                sf: key.sf,
                source: key.source,
                threads: key.threads,
                batch_size: key.batch_size,
                compression: key.compression,
                n,
                latency_ms_min: lat[0],
                latency_ms_median: median(lat.clone()).unwrap(),
                latency_ms_p95: percentile(&lat, 0.95),
                latency_ms_mean: mean,
                latency_ms_stddev: var.sqrt(),
                latency_rsd: if mean > 0.0 { var.sqrt() / mean } else { 0.0 },
                input_rows: ms.last().and_then(|m| m.input_rows),
                rows_per_sec_median: med(|d| d.rows_per_sec),
                cycles_per_row_median: med(|d| d.cycles_per_row),
                instr_per_row_median: med(|d| d.instr_per_row),
                ipc_median: med(|d| d.ipc),
                l1d_misses_per_krow_median: med(|d| d.l1d_misses_per_krow),
                llc_misses_per_krow_median: med(|d| d.llc_misses_per_krow),
            })?;
        }
        w.flush()?;
        Ok(())
    }
}

fn empty_row(key: &Key) -> RunRow<'_> {
    RunRow {
        query: &key.query,
        params: &key.params,
        engine: key.engine,
        sf: key.sf,
        source: key.source,
        threads: key.threads,
        batch_size: key.batch_size,
        compression: key.compression,
        iteration: None,
        status: "",
        message: "",
        plan_ns: None,
        latency_ns: None,
        output_rows: None,
        input_rows: None,
        cycles: None,
        instructions: None,
        l1d_misses: None,
        llc_misses: None,
        rows_per_sec: None,
        cycles_per_row: None,
        instr_per_row: None,
        ipc: None,
        l1d_misses_per_krow: None,
        llc_misses_per_krow: None,
    }
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

/// Nearest-rank percentile of sorted values.
fn percentile(sorted: &[f64], p: f64) -> f64 {
    let rank = ((p * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    sorted[rank - 1]
}

/// Machine and build details, so results stay interpretable later.
#[derive(Serialize)]
struct Env<'a> {
    cpu: String,
    os: String,
    arch: &'static str,
    git_sha: String,
    git_dirty: bool,
    rustc: String,
    build_profile: &'static str,
    counters: &'a CounterInfo,
    counters_note: &'static str,
    args: &'a RunArgs,
}

pub fn write_env(dir: &Path, args: &RunArgs, counters: &CounterInfo) -> std::io::Result<()> {
    let sh = |cmd: &str, a: &[&str]| {
        Command::new(cmd)
            .args(a)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    let cpu = if cfg!(target_os = "macos") {
        sh("sysctl", &["-n", "machdep.cpu.brand_string"])
    } else {
        fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|s| s.lines().find(|l| l.starts_with("model name")).map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string()))
            .unwrap_or_default()
    };
    let os = if cfg!(target_os = "macos") {
        format!("macOS {}", sh("sw_vers", &["-productVersion"]))
    } else {
        sh("uname", &["-sr"])
    };
    let env = Env {
        cpu,
        os,
        arch: std::env::consts::ARCH,
        git_sha: sh("git", &["rev-parse", "HEAD"]),
        git_dirty: !sh("git", &["status", "--porcelain"]).is_empty(),
        rustc: sh("rustc", &["--version"]),
        build_profile: if cfg!(debug_assertions) { "debug" } else { "optimized" },
        counters,
        counters_note: "hardware counters are collected only for threads=1; columns are empty otherwise",
        args,
    };
    fs::write(dir.join("env.json"), serde_json::to_string_pretty(&env)?)
}
