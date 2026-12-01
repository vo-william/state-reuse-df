//! TPC-H tables generated with `tpchgen-arrow`.

use std::sync::Arc;

use datafusion::arrow::datatypes::SchemaRef;
use datafusion::arrow::error::ArrowError;
use datafusion::arrow::record_batch::RecordBatch;
use datafusion::datasource::MemTable;
use datafusion::error::Result;
use datafusion::prelude::SessionContext;
use tpchgen::generators::{
    CustomerGenerator, LineItemGenerator, NationGenerator, OrderGenerator, PartGenerator,
    PartSuppGenerator, RegionGenerator, SupplierGenerator,
};
use tpchgen_arrow::{
    CustomerArrow, LineItemArrow, NationArrow, OrderArrow, PartArrow, PartSuppArrow, RegionArrow,
    SupplierArrow,
};

pub use tpchgen_arrow::DEFAULT_BATCH_SIZE;

/// The 8 TPC-H tables, under their standard SQL names.
pub const TABLES: [&str; 8] = [
    "region", "nation", "part", "supplier", "partsupp", "customer", "orders", "lineitem",
];

/// A generator for one partition of one table, yielding Arrow record batches.
pub type BatchIter = Box<dyn Iterator<Item = std::result::Result<RecordBatch, ArrowError>> + Send>;

/// Schema of a TPC-H table by its SQL name.
pub fn schema(table: &str) -> SchemaRef {
    match table {
        "region" => RegionArrow::schema_ref(),
        "nation" => NationArrow::schema_ref(),
        "part" => PartArrow::schema_ref(),
        "supplier" => SupplierArrow::schema_ref(),
        "partsupp" => PartSuppArrow::schema_ref(),
        "customer" => CustomerArrow::schema_ref(),
        "orders" => OrderArrow::schema_ref(),
        "lineitem" => LineItemArrow::schema_ref(),
        other => panic!("unknown TPC-H table {other}"),
    }
}

/// `nation` and `region` have a fixed size regardless of scale factor and
/// ignore the partition arguments of their generators.
pub fn is_fixed_size(table: &str) -> bool {
    matches!(table, "nation" | "region")
}

/// Generator for partition `part` (1-based) of `part_count` of `table`.
pub fn generator(table: &str, sf: f64, part: i32, part_count: i32, batch_size: usize) -> BatchIter {
    macro_rules! g {
        ($arrow:ident, $gen:ident) => {
            Box::new($arrow::new($gen::new(sf, part, part_count)).with_batch_size(batch_size))
        };
    }
    match table {
        "region" => g!(RegionArrow, RegionGenerator),
        "nation" => g!(NationArrow, NationGenerator),
        "part" => g!(PartArrow, PartGenerator),
        "supplier" => g!(SupplierArrow, SupplierGenerator),
        "partsupp" => g!(PartSuppArrow, PartSuppGenerator),
        "customer" => g!(CustomerArrow, CustomerGenerator),
        "orders" => g!(OrderArrow, OrderGenerator),
        "lineitem" => g!(LineItemArrow, LineItemGenerator),
        other => panic!("unknown TPC-H table {other}"),
    }
}

/// Build an in-memory table with `partitions` partitions, each made of
/// batches of `batch_size` rows.
pub fn mem_table(table: &str, sf: f64, batch_size: usize, partitions: usize) -> Result<MemTable> {
    let n = partitions.max(1);
    let mut parts = Vec::with_capacity(n);
    if is_fixed_size(table) {
        // nation/region ignore the part number, so splitting them would
        // duplicate rows: put everything in partition 0, leave the rest empty.
        parts.push(generator(table, sf, 1, 1, batch_size).collect::<std::result::Result<Vec<_>, _>>()?);
        parts.resize_with(n, Vec::new);
    } else {
        for p in 1..=n as i32 {
            parts.push(
                generator(table, sf, p, n as i32, batch_size)
                    .collect::<std::result::Result<Vec<_>, _>>()?,
            );
        }
    }
    MemTable::try_new(schema(table), parts)
}

/// Generate all 8 TPC-H tables at scale factor `sf` and register them in
/// `ctx` as in-memory tables.
pub fn register_tpch(
    ctx: &SessionContext,
    sf: f64,
    batch_size: usize,
    partitions: usize,
) -> Result<()> {
    for t in TABLES {
        ctx.register_table(t, Arc::new(mem_table(t, sf, batch_size, partitions)?))?;
    }
    Ok(())
}
