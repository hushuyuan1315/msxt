#!/usr/bin/env python3
"""为你的 Cloudflare 区域配置免费套餐 WAF + 可随时增删的后台 IP 白名单。

免费额度：默认 4 条自定义规则 + 1 条限速规则 + 免费托管规则集 + Bot Fight Mode + 1 个自定义 IP 清单；
仅当 .env.deploy 设 ADMIN_IP_ALLOWLIST=1 时，才额外建第 5 条「后台入口 IP 白名单」拦截规则。

【小白两步】
  1. Cloudflare 控制台 → 右上角人形小图标 → 设置 → 用户设置 → API 凭据 → API 令牌
     （**不要点「API 密钥」**，那是拥有完整账号权限的 Global API Key）
     → 点「创建令牌 / Create token」，令牌名称填 msxt-waf：
     - 点「从头开始（Custom）」右边的菜单 →「从 Account 策略开始」，资源保持「包括」= 你的账户（不要选所有账户）；
       在「搜索权限组」搜 列表 / Rule Lists，只勾 Account Rule Lists Write（旧名 Account Filter Lists Edit）
     - 拉到底点「+ 添加新策略」→「从 Zone 策略开始」，资源选「特定区域 / Specific zone」= 你的域名（不要选所有区域）；
       在搜索框只勾 Zone WAF → Edit（WAF 编辑，覆盖自定义规则与限速规则）、Zone Settings → Read（区域设置读取）
       注意：新版 Cloudflare 已无「Zone Rate Limits」权限组，不用找，限速走 Rulesets API
     - 点「继续查看摘要 / Continue to summary」→「创建令牌 / Create token」，复制 cfut_ 开头令牌（只显示一次）
     - 粘贴到项目根目录 .env.deploy 的 CLOUDFLARE_API_TOKEN= 后面
  2. 在项目根目录执行一条命令（域名和高熵入口会自动从 .env.deploy 读取，不用手动设置环境变量）：
     python msxtworker/scripts/apply_waf.py

  白名单清单 msxt_admin_allow 默认创建但不拦截（避免浏览器走 IPv6/代理时把博主自己挡在门外）。
  想开启「仅自己 IP 可进后台」：在 .env.deploy 设 ADMIN_IP_ALLOWLIST=1，把浏览器真实出口 IP（含 IPv6）
  写入本目录 allowlist.txt，再执行 python msxtworker/scripts/apply_waf.py；
  以后加/删 IP 可改 allowlist.txt 重跑，或在控制台「设置 → 配置 → 列表（Lists）→ msxt_admin_allow」直接改。
"""
import ipaddress
import json
import os
import re
import sys
import time
from pathlib import Path
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
ENV_FILE = ROOT / ".env.deploy"


def load_deploy_env(path: Path) -> dict:
    """读取本机私有配置；只用于自动填充，不打印任何值。"""
    values = {}
    if not path.exists():
        return values
    for line in path.read_text(encoding="utf8").splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        values[k.strip()] = v.strip().strip('"').strip("'")
    return values


_deploy = load_deploy_env(ENV_FILE)


def env_or_deploy(key: str) -> str:
    return os.environ.get(key, "").strip() or _deploy.get(key, "").strip()


ZONE = env_or_deploy("CLOUDFLARE_ZONE") or env_or_deploy("DOMAIN")
# 必须与 wrangler.toml 的 ADMIN_ENTRY、msxtfronted/.env.local 的 VITE_ADMIN_ENTRY 保持一致
ADMIN_ENTRY = env_or_deploy("ADMIN_ENTRY").rstrip("/")
TOKEN = env_or_deploy("CLOUDFLARE_API_TOKEN")
if not TOKEN:
    sys.exit(
        "缺少 Cloudflare API 令牌：右上角人形小图标 → 设置 → 用户设置 → API 凭据 → API 令牌\n"
        "→ 创建令牌 → 从头开始，按最小权限加 3 项权限并把 cfut_ 开头令牌粘贴到 .env.deploy 的 CLOUDFLARE_API_TOKEN= 后面；\n"
        "不要使用「API 密钥」页的 Global API Key（完整账号权限）。"
    )
if not ZONE or not ADMIN_ENTRY.startswith("/"):
    sys.exit("缺少域名或后台入口：请先在根目录执行 node scripts/deploy.mjs init 生成 .env.deploy")
LIST_NAME = "msxt_admin_allow"
API = "https://api.cloudflare.com/client/v4"
ALLOWLIST_FILE = Path(__file__).with_name("allowlist.txt")


def call(method: str, path: str, body=None, allow_error=False):
    data = json.dumps(body).encode("utf-8") if body is not None else None
    req = urllib.request.Request(
        API + path,
        data=data,
        method=method,
        headers={
            "Authorization": f"Bearer {TOKEN}",
            "Content-Type": "application/json",
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            result = json.load(resp)
    except urllib.error.HTTPError as e:
        body = e.read().decode("utf-8", "replace")[:800]
        if allow_error:
            return {"__status__": e.code, "__error__": body}
        raise RuntimeError(f"HTTP {e.code} {e.geturl()}: {body}")
    if not result.get("success"):
        if allow_error:
            return {"__error__": result.get("errors")}
        raise RuntimeError(json.dumps(result.get("errors"), ensure_ascii=False))
    return result["result"]


def current_public_ip() -> str:
    try:
        with urllib.request.urlopen("https://www.cloudflare.com/cdn-cgi/trace", timeout=8) as resp:
            text = resp.read().decode("utf-8", "replace")
        m = re.search(r"(?m)^ip=(\S+)$", text)
        if m:
            ipaddress.ip_address(m.group(1))
            return m.group(1)
    except Exception:
        pass
    return ""


def read_allowlist() -> list[str]:
    items: list[str] = []
    seen = set()
    if ALLOWLIST_FILE.exists():
        for raw in ALLOWLIST_FILE.read_text(encoding="utf-8").splitlines():
            line = raw.split("#", 1)[0].strip()
            if not line:
                continue
            try:
                net = str(ipaddress.ip_network(line, strict=False))
            except ValueError:
                print(f"[跳过] 不是合法 IP 或网段: {line}")
                continue
            if net not in seen:
                seen.add(net)
                items.append(net)
    return items


def ensure_ip_list(account_id: str, items: list[str]) -> None:
    lists = call("GET", f"/accounts/{account_id}/rules/lists")
    found = next((x for x in lists if x.get("name") == LIST_NAME and x.get("kind") == "ip"), None)
    if not found:
        found = call("POST", f"/accounts/{account_id}/rules/lists", {
            "kind": "ip",
            "name": LIST_NAME,
            "description": "MSXT 后台管理入口白名单，在控制台 Lists 中增删 IP",
        })
        print(f"[创建] IP 白名单 {LIST_NAME} -> {found['id']}")
    list_id = found["id"]

    # 全量同步为 allowlist.txt 中的 IP（PUT 替换全部条目，请求体必须是 JSON 数组）
    op = call("PUT", f"/accounts/{account_id}/rules/lists/{list_id}/items",
              [{"ip": item} for item in items], allow_error=True)
    if "__error__" in op:
        raise RuntimeError(f"更新 IP 清单失败: {op['__error__']}")
    op_id = op.get("operation_id")
    if op_id:
        for _ in range(15):
            status = call("GET", f"/accounts/{account_id}/rules/lists/bulk_operations/{op_id}")
            state = status.get("status")
            if state == "completed":
                break
            if state == "failed":
                raise RuntimeError(f"IP 清单更新失败: {status}")
            time.sleep(1)
    print(f"[同步] {LIST_NAME} 白名单共 {len(items)} 条: {', '.join(items) if items else '(空)'}")


def sync_ruleset_phase(zone_id: str, phase: str, name: str, rules: list[dict]) -> int:
    """按新版 Rulesets API 同步某一阶段的 MSXT- 规则，保留用户自己建的其他规则。"""
    res = call("GET", f"/zones/{zone_id}/rulesets/phases/{phase}/entrypoint", allow_error=True)
    if "__status__" in res:
        if res["__status__"] != 404:
            raise RuntimeError(f"读取 {phase} 规则集失败: {res['__error__']}")
        call("POST", f"/zones/{zone_id}/rulesets", {
            "name": name,
            "kind": "zone",
            "phase": phase,
            "rules": rules,
        })
        print(f"[创建] {phase} 阶段规则集（{len(rules)} 条）")
        return len(rules)
    if "__error__" in res:
        raise RuntimeError(f"读取 {phase} 规则集失败: {res['__error__']}")

    rs_id = res["id"]
    # 按 MSXT-xx 编号匹配，避免仅调整描述文字时重复创建、撞上免费版 5 条上限
    def rule_key(desc: str) -> str:
        return (desc or "").split(" ")[0]

    existing = {
        rule_key(r.get("description")): r
        for r in res.get("rules", [])
        if rule_key(r.get("description")).startswith("MSXT-")
    }
    for rule in rules:
        desc = rule["description"]
        old = existing.get(rule_key(desc))
        if old:
            if all(old.get(k) == v for k, v in rule.items()):
                print(f"[跳过] 已存在且一致: {desc}")
                continue
            call("DELETE", f"/zones/{zone_id}/rulesets/{rs_id}/rules/{old['id']}")
            print(f"[更新] 删除旧版规则: {desc}")
        call("POST", f"/zones/{zone_id}/rulesets/{rs_id}/rules", rule)
        print(f"[创建] {desc}")
    wanted = {rule_key(r["description"]) for r in rules}
    for key, old in existing.items():
        if key not in wanted:
            call("DELETE", f"/zones/{zone_id}/rulesets/{rs_id}/rules/{old['id']}")
            print(f"[清理] 删除已停用的规则: {old.get('description')}")
    return len(rules)


def main():
    zones = call("GET", f"/zones?name={ZONE}")
    if not zones:
        sys.exit(f"未找到区域 {ZONE}")
    zone_id = zones[0]["id"]
    account_id = zones[0].get("account", {}).get("id")
    if not account_id:
        accts = call("GET", "/accounts")
        account_id = accts[0]["id"] if accts else None
    if not account_id:
        sys.exit("未能获取 Account ID，请确认令牌包含账户读取权限")

    # 白名单：优先 allowlist.txt；文件不存在则自动写入当前公网 IP，避免把自己锁在外面
    items = read_allowlist()
    if not items:
        ip = current_public_ip()
        if ip:
            items = [ip]
            ALLOWLIST_FILE.write_text(
                "# 每行一个 IP 或 CIDR 网段，# 开头为注释\n"
                "# 在 Cloudflare 控制台「设置 → 配置 → 列表（Lists）→ msxt_admin_allow」也可直接改\n"
                f"{ip}\n",
                encoding="utf-8",
            )
            print(f"[初始化] 已自动创建 allowlist.txt 并加入当前公网 IP: {ip}")
        else:
            print("[警告] allowlist.txt 为空且无法自动获取公网 IP，本次不启用 IP 白名单规则")
    ensure_ip_list(account_id, items)

    rules = [
        {
            "description": "MSXT-01 拦截扫描探测路径",
            "expression": '(http.request.uri.path contains "/wp-admin") or (http.request.uri.path contains "/wp-login.php") or (http.request.uri.path contains "/xmlrpc.php") or (http.request.uri.path contains "/.env") or (http.request.uri.path contains "/phpmyadmin")',
            "action": "block",
        },
        {
            "description": "MSXT-02 拦截备份与敏感文件探测",
            "expression": '(http.request.uri.path contains "/.git/") or (http.request.uri.path contains "/.svn/") or ends_with(http.request.uri.path, ".sql") or ends_with(http.request.uri.path, ".bak")',
            "action": "block",
        },
        {
            "description": "MSXT-03 封死旧后台页面与旧管理 API",
            "expression": (
                'starts_with(http.request.uri.path, "/admin") or '
                'starts_with(http.request.uri.path, "/api/admin/") or '
                'starts_with(http.request.uri.path, "/api/auth/") or '
                '(http.request.uri.path eq "/api/settings")'
            ),
            "action": "block",
        },
        {
            "description": "MSXT-04 拦截空 UA 与常见扫描器 UA",
            "expression": '(http.user_agent eq "") or (http.user_agent contains "sqlmap") or (http.user_agent contains "nikto") or (http.user_agent contains "acunetix")',
            "action": "block",
        },
    ]
    # 默认不启用严格 IP 白名单：命令行拿到的 IPv4 常与浏览器出口（IPv6/代理）不同，
    # 直接 block 会把博主自己挡在门外；高熵入口 + Turnstile + 登录限速已足够防护。
    # 需要「仅自己 IP 可进后台」时：在 .env.deploy 设 ADMIN_IP_ALLOWLIST=1，
    # 并把浏览器真实出口 IPv4/IPv6 都写入 allowlist.txt，再重跑本脚本。
    if items and env_or_deploy("ADMIN_IP_ALLOWLIST") == "1":
        rules.append({
            "description": "MSXT-05 后台入口 IP 白名单",
            "expression": f'starts_with(http.request.uri.path, "{ADMIN_ENTRY}") and (not ip.src in ${LIST_NAME})',
            "action": "block",
        })

    # 新版 WAF 自定义规则：http_request_firewall_custom 阶段规则集
    sync_ruleset_phase(zone_id, "http_request_firewall_custom", "MSXT Custom Rules", rules)

    # 免费版 1 条限速规则：http_ratelimit 阶段规则集，只限制高熵入口登录/验证码接口，10 秒 20 次
    rate_rule = {
        "description": "MSXT-RATE-01 登录接口限速",
        "expression": f'starts_with(http.request.uri.path, "{ADMIN_ENTRY}/api/auth/")',
        "action": "block",
        "ratelimit": {
            "characteristics": ["cf.colo.id", "ip.src"],
            "period": 10,
            "requests_per_period": 20,
            "mitigation_timeout": 10,
        },
    }
    try:
        sync_ruleset_phase(zone_id, "http_ratelimit", "MSXT Rate Limit", [rate_rule])
    except Exception as e:
        print(f"[提示] 限速规则未自动创建（可到域名的 Security → Security rules 手动建 10 秒 20 次）: {e}")

    # Bot Fight Mode 需要 Zone Settings Edit；最小权限令牌只给 Read，故失败时提示手动开
    try:
        call("PATCH", f"/zones/{zone_id}/settings/bot_fight_mode", {"value": "on"})
        print("[开启] Bot Fight Mode")
    except Exception:
        print("[提示] Bot Fight Mode 请到域名级 Security → Settings 手动打开（无需放宽令牌权限）")

    print(f"\n完成：免费版自定义规则 {len(rules)}/5 条，限速 1/1，IP 白名单 {LIST_NAME} 已就绪（默认不启用拦截，避免把自己挡在门外）。")
    print("需要「仅自己 IP 可进后台」时：在 .env.deploy 设 ADMIN_IP_ALLOWLIST=1，并把浏览器真实出口 IP（含 IPv6）写入 allowlist.txt 后重跑本脚本。")
    print("另请打开 https://dash.cloudflare.com/?to=/:account/:zone/security/settings")
    print("中文界面点「清除筛选器」看全部项目，打开 Bot Fight Mode 与 Cloudflare managed ruleset 并 Save；")
    print("也可在左侧「应用程序安全 → 安全见解」直接点「Bot Fight 模式未启用」跳转。")


if __name__ == "__main__":
    main()
