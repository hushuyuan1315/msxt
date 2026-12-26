#!/usr/bin/env python3
"""只在本机执行的带外解锁工具（Cloudflare Workers 版的「本地回环维护」）。

安全模型：
  - 本脚本只在本机运行，不部署到 Worker、不请求博客域名、不监听任何端口、
    不接收任何外部网络输入；公开站点上不存在任何解锁 HTTP 路由。
  - 它通过你本机已登录的 Wrangler 凭证直接操作 D1 表 login_lockouts，
    等价于「只有本人持有 Cloudflare 账号登录态才能解锁」。
  - 为避免被本机其他脚本/agent 静默调用，强制要求真实终端交互 + 一次性随机挑战码，
    并移除了所有免确认参数。

用法（在本目录的真实终端执行）：
  python scripts/unlock.py --status   # 只查看当前锁定记录，绝不修改
  python scripts/unlock.py            # 查看记录 → 输入本次随机挑战码后清除

建议：平时保持 `npx wrangler logout`，仅在需要部署或解锁时临时 `npx wrangler login`，
操作完再 logout，让本机磁盘上不留任何可操作 Cloudflare 账号的凭证。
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
TABLE = "login_lockouts"


def d1(sql: str) -> list[dict]:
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
        sys.exit(f"[失败] Wrangler D1 执行出错：\n{proc.stderr.strip() or proc.stdout.strip()}")
    out = proc.stdout.strip()
    # Wrangler 可能在 JSON 前打印警告行，截取第一个 '[' 或 '{'
    start = min((i for i in (out.find("["), out.find("{")) if i >= 0), default=-1)
    if start < 0:
        sys.exit(f"[失败] 未解析到 D1 响应：\n{out}")
    try:
        data = json.loads(out[start:])
    except json.JSONDecodeError as e:
        sys.exit(f"[失败] D1 响应不是合法 JSON：{e}\n{out[start:start + 300]}")
    # --json 模式返回 [{ "results": [...], "success": true, ... }]
    if isinstance(data, list) and data and isinstance(data[0], dict) and "results" in data[0]:
        return data[0]["results"]
    if isinstance(data, dict) and "results" in data:
        return data["results"]
    return data if isinstance(data, list) else []


def main():
    ap = argparse.ArgumentParser(description="本机带外清除 Workers 登录锁定")
    ap.add_argument("--status", action="store_true", help="只查看，不修改")
    args = ap.parse_args()

    if not args.status and not sys.stdin.isatty():
        sys.exit("[拒绝] 检测到非人工终端（管道/脚本/agent 调用），已阻止解锁。")

    rows = d1(f"SELECT scope, failures, locked_until, hard_locked FROM {TABLE} ORDER BY scope")
    if not rows:
        print("[状态] 当前没有任何登录锁定记录。")
        return
    print("[当前锁定记录]")
    now = int(time.time())
    for r in rows:
        fail = r.get("failures") or 0
        until = r.get("locked_until") or 0
        if r.get("hard_locked"):
            kind = "硬锁（只能带外解除）"
        elif until > now:
            end = datetime.datetime.fromtimestamp(until).strftime("%Y-%m-%d %H:%M:%S")
            kind = f"临时锁（至 {end}）"
        else:
            kind = f"未锁定（累计失败 {fail}/7 次）"
        print(f"  - {r.get('scope')}: 失败 {fail} 次 | {kind}")
    if args.status:
        return
    if not sys.stdin.isatty():
        sys.exit("[拒绝] 检测到非人工终端（管道/脚本/agent 调用），已阻止解锁。")
    challenge = "".join(str(os.urandom(1)[0] % 10) for _ in range(6))
    ans = input(f"\n确认清除以上全部锁定记录？请输入本次挑战码 {challenge} 继续：").strip()
    if ans != challenge:
        print("已取消，未做任何修改。")
        return
    d1(f"DELETE FROM {TABLE}")
    left = d1(f"SELECT scope FROM {TABLE}")
    print(f"[完成] 已通过本机 Wrangler 凭证清除锁定，剩余记录 {len(left)} 条。")
    print("建议：操作完成后执行 `npx wrangler logout` 清除本机凭证。")


if __name__ == "__main__":
    main()
