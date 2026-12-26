"""Generate offline D1 audit SQL from verified R2 usage. Never connects to Cloudflare."""
import argparse
from datetime import datetime, timezone


def audit(storage, a, b, month, apply=False):
    if any(type(v) is not int or not 0 <= v <= 2**53 - 1 for v in (storage, a, b)):
        raise ValueError("Expected nonnegative integer usage within the JS safe range")
    if datetime.strptime(month, "%Y-%m").strftime("%Y-%m") != month:
        raise ValueError("Expected YYYY-MM")
    values = f"('storage',{storage}),('{month}:class_a',{a}),('{month}:class_b',{b})"
    prefix = f"WITH actual(k,n) AS (VALUES {values}) "
    if not apply:
        return prefix + """SELECT k, value AS local_estimate, n AS verified,
            n - COALESCE(value,0) AS difference
            FROM actual LEFT JOIN quota_counters ON key=k;"""
    prefix = f"WITH actual(k,n) AS (VALUES {values},('audit:{month}',1)) "
    return prefix + """INSERT INTO quota_counters(key,value,updated_at)
        SELECT k,n,datetime('now') FROM actual WHERE strftime('%Y-%m','now')='""" + month + """'
        ON CONFLICT(key) DO UPDATE SET
        value=CASE WHEN key='storage' THEN excluded.value ELSE MAX(value,excluded.value) END,
        updated_at=excluded.updated_at RETURNING key,value;"""


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("storage_bytes", "class_a", "class_b"):
        parser.add_argument(name, type=int)
    parser.add_argument("--write-sql", action="store_true", help="Only generate SQL. Pause writes and verify totals first.")
    args = parser.parse_args()
    print(audit(args.storage_bytes, args.class_a, args.class_b,
                datetime.now(timezone.utc).strftime("%Y-%m"), args.write_sql))
