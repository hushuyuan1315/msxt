"""Exercise the exact Worker statements on disposable SQLite databases."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from datetime import datetime, timezone
from pathlib import Path
import sqlite3
import tempfile
import unittest

from quota_audit import audit

ROOT = Path(__file__).resolve().parents[1]
SCHEMA = (ROOT / "schema.sql").read_text(encoding="utf8")


def sql(name):
    return (ROOT / "src" / (name + ".sql")).read_text(encoding="utf8")


def reserve(db, size=0, a=0, b=0, month="2026-01"):
    return db.execute(sql("reserve"), (float(size), 9e9, month+":class_a", float(a),
                      9e5, month+":class_b", float(b), 9e6, "now")).fetchall()


class Budget(unittest.TestCase):
    def setUp(self):
        self.db = sqlite3.connect(":memory:", isolation_level=None)
        self.addCleanup(self.db.close)
        self.db.executescript(SCHEMA)

    def totals(self):
        return dict(self.db.execute("SELECT key,value FROM quota_counters"))

    def baseline(self, size=0):
        self.db.execute("INSERT INTO quota_counters VALUES ('storage',?,'now')", (size,))

    def test_missing_and_broken_ledger(self):
        self.assertFalse(reserve(self.db, 1, 1))
        self.assertTrue(reserve(self.db, b=1))
        self.db.execute("DROP TABLE quota_counters")
        with self.assertRaises(sqlite3.DatabaseError):
            reserve(self.db, b=1)

    def test_month_and_atomic_limit(self):
        self.baseline(8_000_000_000)
        self.assertTrue(reserve(self.db, 1_000_000_000, 1))
        self.assertFalse(reserve(self.db, 1, 1, month="2026-02"))
        self.assertNotIn("2026-02:class_a", self.totals())
        self.assertTrue(reserve(self.db, a=900000, month="2026-02"))
        self.assertFalse(reserve(self.db, a=1, b=1, month="2026-02"))
        self.assertNotIn("2026-02:class_b", self.totals())

    def test_range_and_release(self):
        self.baseline(800)
        for _ in range(2):
            self.assertTrue(reserve(self.db, b=1))
        self.assertEqual(self.totals()["2026-01:class_b"], 2)
        for _ in range(2):
            self.db.execute(sql("release"), ("released:v1", 300., "now"))
        self.assertEqual(self.totals()["storage"], 500)

    def test_competing_writers(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "budget.db"
            with closing(sqlite3.connect(path, isolation_level=None)) as db:
                db.executescript(SCHEMA)
                db.execute("INSERT INTO quota_counters VALUES ('storage',8999999999,'now')")
            def attempt(_):
                with closing(sqlite3.connect(path, isolation_level=None)) as db:
                    return bool(reserve(db, 1, 1))
            with ThreadPoolExecutor(8) as pool:
                self.assertEqual(sum(pool.map(attempt, range(16))), 1)

    def test_account_lock(self):
        for i in range(7):
            self.db.execute(sql("lock_failure"), (f"scope{i}", "account:test", 100 + i*18001))
            row = self.db.execute("SELECT failures,locked_until,hard_locked FROM login_lockouts WHERE scope='account:test'").fetchone()
            self.assertEqual(row, (i+1, 100+i*18001+18000 if i in (4,5) else 0, int(i==6)))
        self.assertEqual(self.db.execute("SELECT failures FROM login_lockouts WHERE scope='scope6'").fetchone(), (1,))

    def test_audit(self):
        month = datetime.now(timezone.utc).strftime("%Y-%m")
        self.assertEqual(len(self.db.execute(audit(55, 2, 6, month)).fetchall()), 3)
        self.assertFalse(self.totals())
        for size, b in [(55, 6), (44, 2)]:
            self.db.execute(audit(size, 2, b, month, True)).fetchall()
        self.assertEqual(self.totals()["audit:"+month], 1)
        self.assertEqual(self.totals()["storage"], 44)
        self.assertEqual(self.totals()[month+":class_b"], 6)


if __name__ == "__main__":
    unittest.main()
