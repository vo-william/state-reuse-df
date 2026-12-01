# subop-bench

A benchmark harness that keeps the **overhead** of the declarative
sub-operator abstraction separate from the **benefit** of the
optimizations it enables.

## Baselines (`--engine`)

| Engine | Meaning | Status |
|---|---|---|
| `datafusion` | Unmodified DataFusion physical operators | working |
| `subop` | Sub-operators: same algorithms and pipeline boundaries, no optimization | stub (`skipped`) |
| `subop-opt` | Sub-operators with optimization | stub (`skipped`) |

- `subop` vs `datafusion` measures the cost of the abstraction.
- `subop-opt` vs `subop` measures what the optimizations buy.

All three start from the same SQL and the same registered tables (see
`src/engine.rs`).

## Build

Always benchmark the optimized profile: release, thin LTO, one codegen
unit, debug symbols kept for profilers.

```sh
cargo build -p subop-bench --profile profiling
# binary: target/profiling/subop-bench
```

## Usage

```sh
# single-threaded sweep over all batch sizes, in-memory data, SF 0.1
target/profiling/subop-bench run

# compare sources and two batch sizes for one query
target/profiling/subop-bench run --sf 0.1,1 --source memory,parquet --batch-size 1024,8192 --queries tpch_q1

# one sweep, with extra fanout values (needs SF 1 for f > 10)
target/profiling/subop-bench run --sf 1 --queries join_fanout --param f=1,4,16,64

# with hardware counters (macOS needs root)
sudo target/profiling/subop-bench run --counters on --queries tpch_q1,tpch_q6

# pre-generate Parquet data (run also does this on demand)
target/profiling/subop-bench datagen --sf 0.1,1

# check counter support / list events
sudo target/profiling/subop-bench counters
target/profiling/subop-bench counters --list
```

### Parameters

| Flag | Default | Notes |
|---|---|---|
| `--sf` | `0.1` | TPC-H scale factor list. In-memory data at sf ≥ 10 needs `--force` |
| `--batch-size` | `256,1024,4096,8192,16384` | Session batch size, and also the size of the in-memory batches |
| `--threads` | `1` | `1` runs on a current-thread runtime; N uses N workers and N partitions |
| `--source` | `memory` | `memory` (Arrow `MemTable`) or `parquet` |
| `--engine` | `datafusion` | `datafusion`, `subop`, `subop-opt` |
| `--queries` | all | File stems in `queries/` (selects every variant), or an exact variant such as `join_fanout[f=2]` |
| `--param` | none | Override a template parameter, e.g. `--param f=16,32`. Repeatable |
| `--warmup` / `--iterations` | `2` / `5` | Per (point, query, engine) |
| `--counters` | `auto` | `auto` (use if available), `on` (required), `off` |
| `--llc-event` | none | macOS event to report as `llc_misses` (see below) |
| `--parquet-compression` | `none` | `none`, `snappy`, `zstd` |
| `--parquet-row-group-size` | `131072` | Rows per row group |
| `--out` | `results/<timestamp>` | |

## Outputs (`results/<run>/`)

- `runs.csv`: one row per timed iteration. Columns: latency, plan time,
  input/output rows, raw counters, and the derived metrics
  `rows_per_sec`, `cycles_per_row`, `instr_per_row`, `ipc`,
  `l1d_misses_per_krow` and `llc_misses_per_krow`. Skipped or failed series
  get a `status` row.
- `summary.csv`: per series, latency min/median/p95/mean/stddev and RSD,
  plus the median of each derived metric.
- `operators.csv`: per-operator `output_rows`, `elapsed_compute_ns` and
  `op_rows_per_sec` (input rows / own compute time), from the last
  iteration.
- `env.json`: CPU, OS, git SHA, rustc, build profile, which hardware events
  backed each column, and the full arguments.

## Measurement notes

- **Timed region:** only plan execution (`execute_stream`, drained). Rows are
  counted, never collected. Planning is timed separately (`plan_ns`), and
  plans are rebuilt every iteration.
- **Input rows:** the sum of output rows of the leaf scan operators.
  Per-row metrics divide by this.
- **Counters are per thread:** they're collected only for `--threads 1`,
  where the current-thread runtime runs every task on the measuring
  thread. With Parquet, file reads happen on tokio's blocking pool and
  aren't counted. Latency still includes them.
- **macOS (kperf):** needs `sudo`. The binary loads Apple's private kperf
  frameworks at runtime. The thread is set to the `USER_INTERACTIVE` QoS
  class to favour performance cores.
- **No LLC event on M1:** the M1 exposes no L2 or last-level cache-miss
  event, so `llc_misses` is empty by default. `--llc-event` can report a
  proxy, such as `L1D_CACHE_WRITEBACK` (L1D→L2 traffic) or
  `L2_TLB_MISS_DATA`. The column header stays `llc_misses`, so check
  `env.json` for the event that was used.
- **Linux (perf_event):** cycles, instructions, L1D read misses and LL read
  misses. Needs `kernel.perf_event_paranoid <= 2`.

## Queries

### TPC-H (standard validation parameters)

| Query | Shape |
|---|---|
| `tpch_q1` | Scan, filter, low-cardinality aggregate (4 groups) with many aggregate expressions |
| `tpch_q3` | 3-way join (customer, orders, lineitem), aggregate, top-10 |
| `tpch_q6` | Scan with a selective conjunctive filter, scalar aggregate |
| `tpch_q14` | lineitem ⋈ part, conditional aggregate |

### Custom queries: one per hypothesis

| Query | Hypothesis | Parameter | What to look at |
|---|---|---|---|
| `filter_selectivity` | Selective computation skips unnecessary work | `t`: selectivity = t/10000 (0.01% → 100%) | `cycles_per_row` vs selectivity. The predicate's cost is constant, so the slope is the post-filter work |
| `agg_cardinality` | Aggregation state decomposition scales with group count | `g`: groups (1 → 100k) | `cycles_per_row`, `l1d_misses_per_krow` as state outgrows cache |
| `join_fanout` | Deferred materialization reduces data movement | `f`: exact matches per probe row | `cycles_per_row` vs f. A post-join filter drops 90% of rows before the wide string payload is needed |
| `shared_hash` | Cross-operator reuse removes redundant hashing | none | `instr_per_row`, `subop` vs `subop-opt`. `l_orderkey` is hashed by the join and again by the GROUP BY |
| `batch_dispatch` | Per-batch dispatch overhead stays manageable | none: sweep `--batch-size` | `instr_per_row` as batches shrink |

**Query limits**

- **`agg_cardinality`:** groups on the *dense* order index, because TPC-H
  orderkeys are sparse. The group count is exactly `min(g, 1.5M × SF)`, so it
  saturates at 150k at SF 0.1. The real group count is the query's
  `output_rows`.
- **`join_fanout`:** `f` must be at most `100 × SF`, because the build side is
  suppliers with `s_suppkey <= 100·f`. That means f ≤ 10 at SF 0.1. DataFusion
  fuses the post-join filter into `HashJoinExec`, so that operator's
  `output_rows` counts rows *after* the filter (≈ 10% of f × |lineitem|).
- **`filter_selectivity`:** check the actual selectivity in `operators.csv`
  (FilterExec `output_rows / input_rows`).

### Templates

A query file can declare sweep parameters in its header and use
`{{name}}` placeholders:

```sql
-- @param f = 1,2,4,8
SELECT ... WHERE s_suppkey <= 100 * {{f}}
```

Every combination of values becomes one variant, named `join_fanout[f=4]`.
`params` is its own column in every CSV, so sweeps can be plotted directly.
