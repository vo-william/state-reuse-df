use subop_df::tpch;

use datafusion::error::Result;
use datafusion::prelude::SessionContext;

#[tokio::main]
async fn main() -> Result<()> {
    let sf: f64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.01);

    let ctx = SessionContext::new();
    tpch::register_tpch(&ctx, sf, tpch::DEFAULT_BATCH_SIZE, 1)?;

    ctx.sql(
        "SELECT 'region' AS t, count(*) AS n FROM region UNION ALL
         SELECT 'nation', count(*) FROM nation UNION ALL
         SELECT 'part', count(*) FROM part UNION ALL
         SELECT 'supplier', count(*) FROM supplier UNION ALL
         SELECT 'partsupp', count(*) FROM partsupp UNION ALL
         SELECT 'customer', count(*) FROM customer UNION ALL
         SELECT 'orders', count(*) FROM orders UNION ALL
         SELECT 'lineitem', count(*) FROM lineitem",
    )
    .await?
    .show()
    .await?;

    // TPC-H Q1
    ctx.sql(
        "SELECT l_returnflag, l_linestatus,
                sum(l_quantity) AS sum_qty,
                sum(l_extendedprice) AS sum_base_price,
                sum(l_extendedprice * (1 - l_discount)) AS sum_disc_price,
                sum(l_extendedprice * (1 - l_discount) * (1 + l_tax)) AS sum_charge,
                avg(l_quantity) AS avg_qty,
                avg(l_extendedprice) AS avg_price,
                avg(l_discount) AS avg_disc,
                count(*) AS count_order
         FROM lineitem
         WHERE l_shipdate <= DATE '1998-12-01' - INTERVAL '90' DAY
         GROUP BY l_returnflag, l_linestatus
         ORDER BY l_returnflag, l_linestatus",
    )
    .await?
    .show()
    .await?;

    Ok(())
}
