#!/usr/bin/env python3
"""只在本机执行的「管理员初始密码修复」工具（不部署到 Worker）。

背景：Worker 为适配 Cloudflare 免费版 10ms CPU 限制，Argon2id 参数为 m=512,t=2,p=1；
若 D1 中沿用了本地导出的 m=19456 高参数哈希，WASM 校验会超时，
导致明明输入 admin/admin123 却返回「用户名或密码错误」。

本脚本把 D1 中 admin 的密码哈希重置为 Worker 同参数生成的 admin123 哈希，
并保持 must_change_password = 1（登录后仍会强制改密），同时清除累积的失败锁定记录。

安全模型：与 unlock.py 一致 —— 不请求博客域名、不监听端口、无公网接口；
强制真实终端 + 一次性随机挑战码，拒绝管道/脚本/agent 静默调用。

用法（在 msxtworker 目录的真实终端执行）：
  python scripts/reset_admin.py
"""

import argparse
import datetime
import json
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DB = "msxt-blog"
# 由 Worker 自身 argon2() 参数（m=512,t=2,p=1）生成，对应密码 admin123
TARGET_HASH = "$argon2id$v=19$m=512,t=2,p=1$/XNvC1fBJEQ72jMsYBrmgw$NJyDANhqoPMVIq+h3wpLVGkpvmBYvi8V/87b0qTxVkA"


def d1(sql: str) -> list[dict]:
    if os.name == "nt":
        cmd = f'npx wrangler d1 execute {DB} --remote --json --command "{sql}"'
    else:
        cmd = ["npx", "wrangler", "d1", "execute", DB, "--remote", "--json", "--command", sql]
    proc = subprocess.run(
        cmd,
        cwd=str(ROOT),
        shell=os.name == "nt",
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if proc.returncode != 0:
        sys.exit(f"[失败] Wrangler D1 执行出错：\n{(proc.stderr or proc.stdout).strip()[-500:]}")
    out = proc.stdout.strip()
    start = min((i for i in (out.find("["), out.find("{")) if i >= 0), default=-1)
    if start < 0:
        sys.exit(f"[失败] 未解析到 D1 响应：\n{out[-500:]}")
    try:
        data = json.loads(out[start:])
    except json.JSONDecodeError as e:
        sys.exit(f"[失败] D1 响应不是合法 JSON：{e}")
    if isinstance(data, list) and data and isinstance(data[0], dict) and "results" in data[0]:
        return data[0]["results"]
    if isinstance(data, dict) and "results" in data:
        return data["results"]
    return data if isinstance(data, list) else []


def main():
    ap = argparse.ArgumentParser(description="本机修复管理员初始密码哈希")
    ap.add_argument("--status", action="store_true", help="只查看当前哈希参数，不修改")
    args = ap.parse_args()

    if not args.status and not sys.stdin.isatty():
        sys.exit("[拒绝] 检测到非人工终端（管道/脚本/agent 调用），已阻止修改。")

    rows = d1("SELECT id, username, substr(password_hash,1,34) AS hash_prefix, must_change_password FROM users WHERE username='admin'")
    if not rows:
        sys.exit("[失败] D1 中未找到 admin 账号。")
    r = rows[0]
    print(f"[当前] admin: {r.get('hash_prefix')}... | must_change_password={r.get('must_change_password')}")
    if args.status:
        return

    challenge = "".join(str(os.urandom(1)[0] % 10) for _ in range(6))
    ans = input(f"\n确认将 admin 初始密码修复为 admin123（Worker 低参数哈希）并清除锁定记录？请输入挑战码 {challenge} 继续：").strip()
    if ans != challenge:
        print("已取消，未做任何修改。")
        return

    d1("UPDATE users SET password_hash = '" + TARGET_HASH + "', must_change_password = 1 WHERE username = 'admin'")
    d1("DELETE FROM login_lockouts")
    after = d1("SELECT substr(password_hash,1,34) AS hash_prefix, must_change_password FROM users WHERE username='admin'")
    left = d1("SELECT scope FROM login_lockouts")
    print(f"[完成] 已修复：{after[0].get('hash_prefix')}... | must_change_password={after[0].get('must_change_password')} | 剩余锁定记录 {len(left)} 条")
    print("请用 admin / admin123 登录，登录后按提示强制改为自己的密码；完成后可执行 npx wrangler logout。")


if __name__ == "__main__":
    main()
