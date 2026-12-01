-- Intent: does per-batch dispatch overhead stay manageable?
--
-- Cheap per-row work across scan -> filter -> projection -> aggregate (3
-- groups), so fixed per-batch costs dominate at small batch sizes. No query
-- parameter: run it across batch sizes, e.g.
--   --batch-size 256,1024,4096,8192,16384   (the default)
-- and compare instr_per_row / cycles_per_row as batches shrink.
SELECT l_returnflag, count(*) AS n, sum(l_quantity) AS qty
FROM lineitem
WHERE l_discount < 0.08
GROUP BY l_returnflag
