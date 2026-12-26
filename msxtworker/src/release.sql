WITH credit AS MATERIALIZED (
  SELECT value - ?2 AS remaining FROM quota_counters
  WHERE key = 'storage' AND value >= ?2
    AND NOT EXISTS (SELECT 1 FROM quota_counters WHERE key = ?1)
)
INSERT INTO quota_counters(key, value, updated_at)
SELECT 'storage', remaining, ?3 FROM credit
UNION ALL SELECT ?1, 1, ?3 FROM credit WHERE true
ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at
