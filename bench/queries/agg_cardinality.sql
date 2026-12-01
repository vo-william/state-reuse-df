-- Intent: does aggregation state decomposition scale with group cardinality?
--
-- Groups by `order_index % g` with five aggregate states per group.
-- TPC-H orderkeys are sparse (only 8 of every 32 values are used), so
-- `l_orderkey % g` would miss residues when g is a multiple of 16 or 32.
-- `(l_orderkey / 32) * 8 + l_orderkey % 8` undoes the key spreading and
-- gives the dense order index, so the group count is exactly min(g, #orders).
-- Groups saturate at the number of orders (1.5M * SF; 150k at SF 0.1).
-- The real group count is this query's output_rows in runs.csv.
-- Compare cycles_per_row and l1d_misses_per_krow as g grows past cache size.
--
-- @param g = 1,10,100,1000,10000,100000
SELECT
    ((l_orderkey / 32) * 8 + l_orderkey % 8) % {{g}} AS k,
    count(*) AS n,
    sum(l_quantity) AS qty,
    sum(l_extendedprice) AS price,
    min(l_discount) AS min_disc,
    max(l_tax) AS max_tax
FROM lineitem
GROUP BY k
