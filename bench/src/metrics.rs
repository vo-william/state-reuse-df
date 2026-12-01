//! Metrics taken from an executed DataFusion plan, plus derived ratios.

use std::sync::Arc;

use datafusion::physical_plan::{ExecutionPlan, StatisticsArgs, StatisticsContext};
use serde::Serialize;

use crate::counters::CounterSample;

/// Per-operator metrics from one execution. `input_rows` is the sum of the
/// children's output rows; for leaf scans it equals `output_rows`.
#[derive(Debug, Clone, Serialize)]
pub struct OperatorStats {
    /// Pre-order position in the plan tree (0 = root).
    pub op_index: usize,
    pub depth: usize,
    pub op_name: String,
    pub input_rows: Option<usize>,
    pub output_rows: Option<usize>,
    pub elapsed_compute_ns: Option<usize>,
    /// Operator throughput: input rows per second of the operator's own compute time.
    pub op_rows_per_sec: Option<f64>,
}

/// Walk the plan tree in pre-order and collect per-operator metrics.
pub fn operator_stats(plan: &Arc<dyn ExecutionPlan>) -> Vec<OperatorStats> {
    fn walk(plan: &Arc<dyn ExecutionPlan>, depth: usize, out: &mut Vec<OperatorStats>) {
        let metrics = plan.metrics().map(|m| m.aggregate_by_name());
        let output_rows = metrics.as_ref().and_then(|m| m.output_rows()).or_else(|| leaf_rows(plan));
        let elapsed = metrics.as_ref().and_then(|m| m.elapsed_compute());
        let children = plan.children();
        let input_rows = if children.is_empty() {
            output_rows
        } else {
            children
                .iter()
                .map(|c| c.metrics().and_then(|m| m.output_rows()).or_else(|| leaf_rows(c)))
                .sum::<Option<usize>>()
        };
        out.push(OperatorStats {
            op_index: out.len(),
            depth,
            op_name: plan.name().to_string(),
            input_rows,
            output_rows,
            elapsed_compute_ns: elapsed,
            op_rows_per_sec: match (input_rows, elapsed) {
                (Some(r), Some(ns)) if ns > 0 => Some(r as f64 / (ns as f64 / 1e9)),
                _ => None,
            },
        });
        for c in children {
            walk(c, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(plan, 0, &mut out);
    out
}

/// Some leaf scans (e.g. in-memory `MemTable` scans) record no
/// `output_rows` metric. For leaves, fall back to the row count from exact
/// statistics, which is correct as long as the scan has no pushed-down filter.
fn leaf_rows(plan: &Arc<dyn ExecutionPlan>) -> Option<usize> {
    if !plan.children().is_empty() {
        return None;
    }
    let stats = StatisticsContext::new()
        .compute(plan.as_ref(), &StatisticsArgs::new())
        .ok()?;
    match stats.num_rows.is_exact() {
        Some(true) => stats.num_rows.get_value().copied(),
        _ => None,
    }
}

/// Rows read by the query: the sum of output rows over leaf (scan) operators.
pub fn input_rows(ops: &[OperatorStats], plan: &Arc<dyn ExecutionPlan>) -> Option<usize> {
    fn leaves(plan: &Arc<dyn ExecutionPlan>, idx: &mut usize, out: &mut Vec<usize>) {
        if plan.children().is_empty() {
            out.push(*idx);
        }
        *idx += 1;
        for c in plan.children() {
            leaves(c, idx, out);
        }
    }
    let mut idx = 0;
    let mut leaf_idx = Vec::new();
    leaves(plan, &mut idx, &mut leaf_idx);
    leaf_idx.iter().map(|&i| ops[i].output_rows).sum()
}

/// Ratios derived from one timed execution.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Derived {
    pub rows_per_sec: Option<f64>,
    pub cycles_per_row: Option<f64>,
    pub instr_per_row: Option<f64>,
    pub ipc: Option<f64>,
    pub l1d_misses_per_krow: Option<f64>,
    pub llc_misses_per_krow: Option<f64>,
}

pub fn derive(latency_ns: u64, input_rows: Option<usize>, c: &CounterSample) -> Derived {
    let rows = input_rows.filter(|&r| r > 0).map(|r| r as f64);
    let per_row = |v: Option<u64>| Some(v? as f64 / rows?);
    Derived {
        rows_per_sec: rows.map(|r| r / (latency_ns.max(1) as f64 / 1e9)),
        cycles_per_row: per_row(c.cycles),
        instr_per_row: per_row(c.instructions),
        ipc: match (c.instructions, c.cycles) {
            (Some(i), Some(cy)) if cy > 0 => Some(i as f64 / cy as f64),
            _ => None,
        },
        l1d_misses_per_krow: per_row(c.l1d_misses).map(|v| v * 1000.0),
        llc_misses_per_krow: per_row(c.llc_misses).map(|v| v * 1000.0),
    }
}
