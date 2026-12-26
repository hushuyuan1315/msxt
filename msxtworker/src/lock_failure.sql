INSERT INTO login_lockouts(scope, failures, locked_until, hard_locked, updated_at)
SELECT ?1, 1, 0, 0, ?3
UNION ALL SELECT ?2, 1, 0, 0, ?3 WHERE ?2 <> '' AND ?2 <> ?1
ON CONFLICT(scope) DO UPDATE SET
  failures = failures + 1,
  locked_until = CASE WHEN failures + 1 >= 7 THEN 0
                      WHEN failures + 1 >= 5 THEN ?3 + 18000 ELSE 0 END,
  hard_locked = MAX(hard_locked, failures + 1 >= 7),
  updated_at = ?3
