-- A single SQLite statement checks every requested resource before changing any row.
WITH delta(k, n, cap) AS (VALUES ('storage', ?1, ?2), (?3, ?4, ?5), (?6, ?7, ?8)),
budget AS MATERIALIZED (
  SELECT k, n, cap, q.value AS used FROM delta
  LEFT JOIN quota_counters q ON q.key = k WHERE n > 0
)
INSERT INTO quota_counters(key, value, updated_at)
SELECT k, n, ?9 FROM budget
WHERE NOT EXISTS (
  SELECT 1 FROM budget WHERE (k = 'storage' AND used IS NULL)
    OR (used IS NOT NULL AND (typeof(used) <> 'integer' OR used < 0))
    OR COALESCE(used, 0) > cap - n
)
ON CONFLICT(key) DO UPDATE SET value = value + excluded.value, updated_at = excluded.updated_at
RETURNING key, value
