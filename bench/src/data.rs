//! Table registration for in-memory Arrow and Parquet sources.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use datafusion::datasource::MemTable;
use datafusion::error::{DataFusionError, Result};
use datafusion::parquet::arrow::ArrowWriter;
use datafusion::parquet::basic::{Compression as PqCompression, ZstdLevel};
use datafusion::parquet::file::properties::WriterProperties;
use datafusion::prelude::{ParquetReadOptions, SessionContext};
use subop_df::tpch;

use crate::config::{BenchPoint, Compression, ParquetArgs, Source};

/// Directory for one Parquet data set.
pub fn parquet_dir(args: &ParquetArgs, sf: f64) -> PathBuf {
    args.data_dir
        .join(format!("sf{sf}-{}-rg{}", args.compression.name(), args.row_group_size))
}

/// Generate Parquet files for all 8 tables at `sf`, skipping tables whose
/// file already exists. Each table is streamed from the generator into one
/// file, so memory use stays low.
pub fn generate_parquet(args: &ParquetArgs, sf: f64) -> Result<PathBuf> {
    let dir = parquet_dir(args, sf);
    fs::create_dir_all(&dir)?;
    let compression = match args.compression {
        Compression::None => PqCompression::UNCOMPRESSED,
        Compression::Snappy => PqCompression::SNAPPY,
        Compression::Zstd => PqCompression::ZSTD(ZstdLevel::default()),
    };
    let props = WriterProperties::builder()
        .set_compression(compression)
        .set_max_row_group_row_count(Some(args.row_group_size))
        .build();

    for table in tpch::TABLES {
        let path = dir.join(format!("{table}.parquet"));
        if path.exists() {
            continue;
        }
        let start = Instant::now();
        let tmp = dir.join(format!("{table}.parquet.tmp"));
        let mut writer = ArrowWriter::try_new(File::create(&tmp)?, tpch::schema(table), Some(props.clone()))?;
        let mut rows = 0;
        for batch in tpch::generator(table, sf, 1, 1, tpch::DEFAULT_BATCH_SIZE) {
            let batch = batch?;
            rows += batch.num_rows();
            writer.write(&batch)?;
        }
        writer.close()?;
        fs::rename(&tmp, &path)?;
        eprintln!(
            "  generated {} ({rows} rows, {:.1}s)",
            path.display(),
            start.elapsed().as_secs_f64()
        );
    }
    Ok(dir)
}

/// Registers tables for a bench point, reusing generated data between points
/// that share it.
pub struct DataManager {
    parquet: ParquetArgs,
    /// In-memory tables for the most recent (sf, batch_size, partitions).
    /// Only one set is kept, to bound memory use.
    mem: Option<((u64, usize, usize), Vec<(&'static str, Arc<MemTable>)>)>,
}

impl DataManager {
    pub fn new(parquet: ParquetArgs) -> Self {
        Self { parquet, mem: None }
    }

    pub async fn register(&mut self, ctx: &SessionContext, point: &BenchPoint) -> Result<()> {
        match point.source {
            Source::Memory => self.register_memory(ctx, point),
            Source::Parquet => self.register_parquet(ctx, point).await,
        }
    }

    fn register_memory(&mut self, ctx: &SessionContext, p: &BenchPoint) -> Result<()> {
        let key = (p.sf.to_bits(), p.batch_size, p.threads);
        if self.mem.as_ref().map(|(k, _)| *k) != Some(key) {
            // Drop the previous set before generating the next one.
            self.mem = None;
            let start = Instant::now();
            let tables = tpch::TABLES
                .iter()
                .map(|&t| Ok((t, Arc::new(tpch::mem_table(t, p.sf, p.batch_size, p.threads)?))))
                .collect::<Result<Vec<_>>>()?;
            eprintln!(
                "  generated in-memory sf={} batch={} partitions={} ({:.1}s)",
                p.sf,
                p.batch_size,
                p.threads,
                start.elapsed().as_secs_f64()
            );
            self.mem = Some((key, tables));
        }
        for (name, table) in &self.mem.as_ref().unwrap().1 {
            ctx.register_table(*name, Arc::clone(table) as _)?;
        }
        Ok(())
    }

    async fn register_parquet(&mut self, ctx: &SessionContext, p: &BenchPoint) -> Result<()> {
        let dir = generate_parquet(&self.parquet, p.sf)?;
        for table in tpch::TABLES {
            let path = dir.join(format!("{table}.parquet"));
            ctx.register_parquet(table, path_str(&path)?, ParquetReadOptions::default())
                .await?;
        }
        Ok(())
    }
}

fn path_str(p: &Path) -> Result<&str> {
    p.to_str()
        .ok_or_else(|| DataFusionError::Execution(format!("non-UTF-8 path {}", p.display())))
}
