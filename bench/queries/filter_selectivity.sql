-- Intent: does selective computation reduce unnecessary work?
--
-- l_partkey is uniform, so `l_partkey % 10000 < t` keeps t/10000 of the rows
-- (0.01% .. 100%). The predicate costs the same at every point; only the
-- post-filter work (the aggregate expressions) shrinks with selectivity.
-- Compare cycles_per_row / instr_per_row across t: ideal cost per input row
-- falls toward the cost of the predicate alone as t -> 1.
-- Check actual selectivity in operators.csv (FilterExec output/input rows).
--
-- @param t = 1,10,100,1000,5000,9000,10000
SELECT
    sum(l_extendedprice * (1 - l_discount) * (1 + l_tax)) AS charge,
    sum(l_quantity) AS qty,
    avg(l_discount) AS avg_disc,
    count(*) AS n
FROM lineitem
WHERE l_partkey % 10000 < {{t}}
