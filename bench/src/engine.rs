//! The engines under test. Every engine starts from the same SQL text and
//! the same registered tables; only how the query is planned and executed
//! differs.

use std::sync::Arc;

use datafusion::error::{DataFusionError, Result};
use datafusion::execution::TaskContext;
use datafusion::physical_plan::{ExecutionPlan, execute_stream};
use datafusion::prelude::SessionContext;
use futures::StreamExt;

use crate::config::EngineKind;

/// What a query execution produced. Batches are counted and dropped, never
/// kept, so result materialization doesn't affect the measurement.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExecOutput {
    pub output_rows: usize,
    pub output_batches: usize,
}

impl EngineKind {
    pub fn name(self) -> &'static str {
        match self {
            EngineKind::Datafusion => "datafusion",
            EngineKind::Subop => "subop",
            EngineKind::SubopOpt => "subop-opt",
        }
    }

    /// Plan `sql` into an executable physical plan. Not part of the timed
    /// region (reported separately as `plan_ns`).
    pub async fn plan(self, ctx: &SessionContext, sql: &str) -> Result<Arc<dyn ExecutionPlan>> {
        match self {
            EngineKind::Datafusion => ctx.sql(sql).await?.create_physical_plan().await,
            // TODO: lower the DataFusion physical plan into sub-operators,
            // keeping the same algorithms and pipeline boundaries.
            EngineKind::Subop => Err(DataFusionError::NotImplemented(
                "sub-operator engine (unoptimized) is not implemented yet".into(),
            )),
            // TODO: same as `Subop`, then run the sub-operator optimizer.
            EngineKind::SubopOpt => Err(DataFusionError::NotImplemented(
                "sub-operator engine (optimized) is not implemented yet".into(),
            )),
        }
    }

    /// Execute a plan to completion. This is the timed region.
    pub async fn execute(
        self,
        plan: Arc<dyn ExecutionPlan>,
        task_ctx: Arc<TaskContext>,
    ) -> Result<ExecOutput> {
        let mut stream = execute_stream(plan, task_ctx)?;
        let mut out = ExecOutput::default();
        while let Some(batch) = stream.next().await {
            let batch = batch?;
            out.output_rows += batch.num_rows();
            out.output_batches += 1;
        }
        Ok(out)
    }
}
