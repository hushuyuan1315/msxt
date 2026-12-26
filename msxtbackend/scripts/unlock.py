"""本机一键清除登录锁定。

仅调用只绑定 127.0.0.1 的本地维护端口（默认 3002），不会经过公网路由。
用法：python scripts/unlock.py
"""

import json
import os
import pathlib
import re
import urllib.error
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
ENV = ROOT / ".env"

text = ENV.read_text(encoding="utf-8") if ENV.exists() else ""
match = re.search(r"^ADMIN_UNLOCK_TOKEN=\"?([^\"\n#]+)\"?\s*$", text, re.M)
token = os.environ.get("ADMIN_UNLOCK_TOKEN") or (match.group(1) if match else "")
if not token:
    raise SystemExit("未找到 ADMIN_UNLOCK_TOKEN，请在 .env 中配置或设置环境变量")

addr = os.environ.get("LOCAL_ADMIN_ADDR", "127.0.0.1:3002")
host = addr.rsplit(":", 1)[0]
if host not in ("127.0.0.1", "localhost", "::1"):
    raise SystemExit("拒绝调用非回环地址，维护接口只允许本机访问")

req = urllib.request.Request(
    f"http://{addr}/api/admin/unlock",
    method="POST",
    headers={"X-Unlock-Token": token},
)
try:
    with urllib.request.urlopen(req, timeout=5) as resp:
        print(resp.status, resp.read().decode("utf-8"))
except urllib.error.HTTPError as exc:
    raise SystemExit(f"{exc.code} {exc.read().decode('utf-8')}")
