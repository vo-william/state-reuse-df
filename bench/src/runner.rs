//! Drives the sweep: one runtime and session per bench point, then warmup
//! and timed iterations for every (query, engine).

use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use datafusion::error::DataFusionError;
use datafusion::prelude::{SessionConfig, SessionContext};
use tokio::runtime::{Builder, Runtime};

use crate::config::{BenchPoint, CounterMode, DEFAULT_RESULTS_DIR, RunArgs};
use crate::counters::{self, CounterBackend, CounterSample, Noop};
use crate::data::DataManager;
use crate::metrics;
use crate::queries;
use crate::report::{Key, Report, write_env};

type BoxError = Box<dyn std::error::Error>;

/// Single-threaded runs use a current-thread runtime, so every task runs on
/// the calling thread and per-thread counters see all of the work.
fn runtime(threads: usize) -> std::io::Result<Runtime> {
    if threads == 1 {
        Builder::new_current_thread().enable_all().build()
    } else {
        Builder::new_multi_thread().worker_threads(threads).enable_all().build()
    }
}

/// On macOS, ask the scheduler to keep this thread on performance cores.
fn prefer_performance_cores() {
    #[cfg(target_os = "macos")]
    // SAFETY: only changes the calling thread's scheduling class.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
}

fn open_counters(args: &RunArgs) -> Result<Box<dyn CounterBackend>, BoxError> {
    Ok(match args.counters {
        CounterMode::Off => Box::new(Noop::new("disabled")),
        CounterMode::On => counters::open(args.llc_event.as_deref())?,
        CounterMode::Auto => match counters::open(args.llc_event.as_deref()) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("note: hardware counters unavailable ({e}); recording timing only");
                Box::new(Noop::new(&e))
            }
        },
    })
}

pub fn run(args: RunArgs) -> Result<(), BoxError> {
    args.validate()?;
    if cfg!(debug_assertions) {
        eprintln!("warning: debug build; use `--profile profiling` for meaningful numbers");
    }
    let overrides = queries::parse_overrides(&args.params)?;
    let queries = queries::load(&args.query_dir, &args.queries, &overrides)?;
    let points = args.points();
    let out = args.out.clone().unwrap_or_else(|| {
        let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        PathBuf::from(DEFAULT_RESULTS_DIR).join(ts.to_string())
    });

    prefer_performance_cores();
    let mut counters = open_counters(&args)?;
    let mut report = Report::create(&out)?;
    write_env(report.dir(), &args, counters.info())?;
    let mut data = DataManager::new(args.parquet.clone());

    eprintln!(
        "{} points x {} query variants x {} engines -> {}",
        points.len(),
        queries.len(),
        args.engine.len(),
        report.dir().display()
    );
    for (pi, point) in points.iter().enumerate() {
        eprintln!(
            "[{}/{}] sf={} source={:?} threads={} batch={}",
            pi + 1,
            points.len(),
            point.sf,
            point.source,
            point.threads,
            point.batch_size
        );
        let rt = runtime(point.threads)?;
        let config = SessionConfig::new()
            .with_batch_size(point.batch_size)
            .with_target_partitions(point.threads);
        let ctx = SessionContext::new_with_config(config);
        rt.block_on(data.register(&ctx, point))?;

        for q in &queries {
            for &engine in &args.engine {
                let key = Key::new(q, engine.name(), point, &args);
                run_series(&rt, &ctx, &args, point, &key, engine, &q.sql, counters.as_mut(), &mut report)?;
            }
        }
        report.flush()?;
    }
    report.finish()?;
    eprintln!("results written to {}", out.display());
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_series(
    rt: &Runtime,
    ctx: &SessionContext,
    args: &RunArgs,
    point: &BenchPoint,
    key: &Key,
    engine: crate::config::EngineKind,
    sql: &str,
    counters: &mut dyn CounterBackend,
    report: &mut Report,
) -> Result<(), BoxError> {
    // Per-thread counters only see all the work when everything runs on this thread.
    let use_counters = point.threads == 1;
    let mut latencies = Vec::with_capacity(args.iterations);

    for i in 0..args.warmup + args.iterations {
        // Re-plan every iteration: operators accumulate metrics and state.
        let t = Instant::now();
        let plan = match rt.block_on(engine.plan(ctx, sql)) {
            Ok(p) => p,
            Err(DataFusionError::NotImplemented(msg)) => {
                eprintln!("  {:<24} {:<10} skipped: {msg}", key.name(), key.engine);
                report.record_status(key, "skipped", &msg)?;
                return Ok(());
            }
            Err(e) => {
                eprintln!("  {:<24} {:<10} plan error: {e}", key.name(), key.engine);
                report.record_status(key, "error", &e.to_string())?;
                return Ok(());
            }
        };
        let plan_ns = t.elapsed().as_nanos() as u64;
        let task_ctx = ctx.task_ctx();

        if use_counters {
            counters.start();
        }
        let t = Instant::now();
        let result = rt.block_on(engine.execute(plan.clone(), task_ctx));
        let latency_ns = t.elapsed().as_nanos() as u64;
        let sample = if use_counters { counters.stop() } else { CounterSample::default() };

        let output = match result {
            Ok(o) => o,
            Err(e) => {
                eprintln!("  {:<24} {:<10} execution error: {e}", key.name(), key.engine);
                report.record_status(key, "error", &e.to_string())?;
                return Ok(());
            }
        };
        if i < args.warmup {
            continue;
        }
        let ops = metrics::operator_stats(&plan);
        let input_rows = metrics::input_rows(&ops, &plan);
        let derived = metrics::derive(latency_ns, input_rows, &sample);
        report.record_ok(key, i - args.warmup, plan_ns, latency_ns, output.output_rows, input_rows, &sample, &derived)?;
        if i + 1 == args.warmup + args.iterations {
            report.record_operators(key, &ops)?;
        }
        latencies.push(latency_ns as f64 / 1e6);
    }

    latencies.sort_by(f64::total_cmp);
    eprintln!(
        "  {:<24} {:<10} median {:>9.2} ms  (min {:.2})",
        key.name(),
        key.engine,
        latencies[latencies.len() / 2],
        latencies[0]
    );
    Ok(())
}
