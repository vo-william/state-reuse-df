-- Intent: does cross-operator reuse eliminate redundant hash computation?
--
-- l_orderkey is hashed for the join (build on orders, probe on lineitem) and
-- again for the GROUP BY on the same key. DataFusion recomputes the hash in
-- each operator; sub-operators can compute it once and share it.
-- Compare instr_per_row between `subop` and `subop-opt`.
SELECT
    l_orderkey,
    count(*) AS n,
    sum(l_extendedprice) AS price,
    max(o_orderdate) AS orderdate,
    max(o_totalprice) AS totalprice
FROM lineitem
JOIN orders ON l_orderkey = o_orderkey
GROUP BY l_orderkey
