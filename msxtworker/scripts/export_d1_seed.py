#!/usr/bin/env python3
"""把本地 SQLite (msxtbackend/data/blog.db) 安全导出为 Cloudflare D1 可执行 SQL。

用法：
  python scripts/export_d1_seed.py
  python scripts/export_d1_seed.py --db ../msxtbackend/data/blog.db --out d1-seed.sql

导入到 D1：
  npx wrangler d1 execute msxt-blog --remote --file=./d1-seed.sql

注意：导出语句中的字符串全部做 '' 转义，不信任数据库内的任何文本内容；
数据与代码分离，D1 侧所有业务查询仍然必须使用 prepare().bind_refs() 预编译参数绑定。
"""

import argparse
import sqlite3
from pathlib import Path

TABLES = [
    "settings",
    "users",
    "categories",
    "posts",
    "comments",
    "post_reactions",
    "projects",
    "contacts",
    "templates",
    "visit_logs",
    "login_lockouts",
    "media_index",
    "upload_sessions",
]


def sql_literal(value):
    if value is None:
        return "NULL"
    if isinstance(value, (int, float)):
        return str(value)
    if isinstance(value, (bytes, bytearray)):
        return "X'" + bytes(value).hex().upper() + "'"
    text = str(value).replace("'", "''")
    return "'" + text + "'"


def main():
    root = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description="Export local SQLite data for Cloudflare D1")
    parser.add_argument("--db", default=str(root.parent / "msxtbackend" / "data" / "blog.db"))
    parser.add_argument("--out", default=str(root / "d1-seed.sql"))
    args = parser.parse_args()

    db_path = Path(args.db)
    if not db_path.exists():
        raise SystemExit(f"找不到数据库文件: {db_path}")

    conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    conn.row_factory = sqlite3.Row
    lines = [
        "-- 由 scripts/export_d1_seed.py 从本地 SQLite 导出",
        "-- 导入：npx wrangler d1 execute msxt-blog --remote --file=./d1-seed.sql",
        "-- D1 不支持显式 BEGIN TRANSACTION / PRAGMA foreign_keys，故直接按顺序输出 INSERT",
    ]
    for table in TABLES:
        exists = conn.execute(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", (table,)
        ).fetchone()
        if not exists:
            continue
        rows = conn.execute(f'SELECT * FROM "{table}"').fetchall()
        if not rows:
            continue
        cols = rows[0].keys()
        col_sql = ", ".join(f'"{c}"' for c in cols)
        lines.append(f"-- {table}: {len(rows)} rows")
        for row in rows:
            values = ", ".join(sql_literal(row[c]) for c in cols)
            lines.append(f'INSERT INTO "{table}" ({col_sql}) VALUES ({values});')
        print(f"{table}: {len(rows)} 行")
    lines += [""]

    out_path = Path(args.out)
    out_path.write_text("\n".join(lines), encoding="utf-8")
    conn.close()
    print(f"已生成 {out_path} ({out_path.stat().st_size} 字节)")


if __name__ == "__main__":
    main()
