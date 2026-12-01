-- Intent: does deferred materialization reduce data movement?
--
-- Build side: suppliers with s_suppkey <= 100*f, keyed by s_suppkey % 100, so
-- each key 0..99 has exactly f build rows and every lineitem probe row
-- matches exactly f rows (join output = f * |lineitem|).
-- The post-join predicate needs columns from both sides, so it can't be
-- pushed below the join; it keeps ~10% of joined rows. Only those survivors
-- need the wide string payload, which is the data movement deferred
-- materialization should avoid.
--
-- Limit: f <= 100 * SF (10000 * SF suppliers): f <= 10 at SF 0.1, f <= 100 at
-- SF 1. Use `--param f=...` to go beyond the defaults.
--
-- @param f = 1,2,4,8
SELECT
    count(*) AS n,
    max(s_name) AS s_name,
    max(s_address) AS s_address,
    max(s_comment) AS s_comment,
    max(l_comment) AS l_comment
FROM lineitem
JOIN supplier ON l_suppkey % 100 = s_suppkey % 100
WHERE s_suppkey <= 100 * {{f}}
  AND (l_orderkey + s_suppkey) % 10 = 0
