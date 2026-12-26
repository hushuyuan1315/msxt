#!/usr/bin/env python3
"""一键配置 Resend 告警邮件（先发测试邮件确认能收到，再写入 Cloudflare Secrets）。

【小白步骤】
  1. 打开 https://resend.com → 注册/登录（免费 100 封/天，不开 Pay-as-you-go 绝不扣费）
  2. API Keys → Create API Key → 选 "Sending access" → 复制 re_ 开头的密钥（只显示一次）
  3. 发件人二选一：
     A. 最省事：先用 Resend 官方测试地址 onboarding@resend.dev
        （只能发给你注册 Resend 时用的那个邮箱，即下方 MAIL_TO）
     B. 用自己域名：Domains → Add domain → 填你的域名 →
        按页面给出的 SPF / DKIM / DMARC 记录去 Cloudflare DNS 里添加并点 Verify，
        验证通过后可用 alert@你的域名 发给任意邮箱
  4. 在本目录终端执行（推荐无参运行，API Key 不回显、不进终端历史）：
     python scripts/setup_mail.py
     按提示粘贴 re_ 开头的密钥，并按提示输入收件人（或先设置环境变量 MAIL_TO）。
     需要自定义时再带参数：python scripts/setup_mail.py re_xxx alert@你的域名 you@example.com
     若本机网络仍被 Cloudflare 1010 拦住，可加 --no-test 跳过测试邮件、直接写入 Secrets，
     再到后台点「获取验证码」由 Cloudflare Worker 侧发信验证。

 secrets 写入后即时生效，无需重新 wrangler deploy；脚本不会把密钥写入任何本地文件。
"""
import argparse
import getpass
import json
import os
import subprocess
import sys
from pathlib import Path
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_FROM = "onboarding@resend.dev"
DEFAULT_TO = os.environ.get("MAIL_TO", "").strip()


def send_test(api_key: str, mail_from: str, mail_to: str) -> None:
    body = {
        "from": mail_from,
        "to": [mail_to],
        "subject": "码上星途 · 告警邮件已打通",
        "html": (
            "<div style=\"font-family:sans-serif;padding:24px;background:#0f172a;color:#f8fafc;border-radius:12px\">"
            "<h2 style=\"color:#818cf8\">✅ 告警邮件配置成功</h2>"
            "<p>以后 R2 免费额度 80% 预警、超额拒存通知、异常扫描告警都会发到这个邮箱。</p>"
            "<p style=\"font-size:12px;color:#94a3b8\">码上星途 · Cloudflare Worker</p></div>"
        ),
        "text": "码上星途告警邮件配置成功。以后额度预警、超额拒存与异常扫描告警会发到这个邮箱。",
    }
    # Cloudflare 会对 Python-urllib 默认 UA 返回 1010；使用常规浏览器 UA 避免误判
    req = urllib.request.Request(
        "https://api.resend.com/emails",
        data=json.dumps(body).encode("utf-8"),
        method="POST",
        headers={
            "Authorization": f"Bearer {api_key}",
            "Content-Type": "application/json",
            "User-Agent": (
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 "
                "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
            ),
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            result = json.load(resp)
            print(f"[成功] 测试邮件已发送 -> {mail_to} (id={result.get('id')})")
    except urllib.error.HTTPError as e:
        detail = e.read().decode("utf-8", "replace")
        sys.exit(f"[失败] Resend 返回 {e.code}：{detail}\n请检查 API Key、发件人是否已验证、收件人是否与 Resend 注册邮箱一致。")


def put_secret(name: str, value: str) -> None:
    print(f"[写入] Cloudflare Secret: {name}")
    # Windows 下 shell=True 必须用字符串命令，否则 CreateProcess 找不到 npx(.cmd)；
    # 密钥仍只通过 stdin 传入，不进命令行参数、终端历史或本地文件。
    cmd = f"npx wrangler secret put {name}" if os.name == "nt" else ["npx", "wrangler", "secret", "put", name]
    proc = subprocess.run(
        cmd,
        input=value + "\n",
        text=True,
        cwd=str(ROOT),
        shell=os.name == "nt",
    )
    if proc.returncode != 0:
        sys.exit(f"[失败] 写入 {name} 失败（退出码 {proc.returncode}）：\n{(proc.stderr or proc.stdout or '').strip()[-500:]}")


def main():
    ap = argparse.ArgumentParser(description="一键配置 Resend 告警邮件")
    ap.add_argument("args", nargs="*", help="[API Key] [发件人] [收件人]；不填则交互式不回显输入")
    ap.add_argument("--no-test", action="store_true", help="跳过测试邮件，只写入 Secrets")
    opts = ap.parse_args()
    # 推荐不回显输入，避免 API Key 留在终端历史 / 进程参数中
    if not opts.args:
        api_key = getpass.getpass("请输入 Resend API Key（输入不显示，粘贴后回车）: ").strip()
        mail_from = DEFAULT_FROM
        mail_to = DEFAULT_TO or input("请输入告警收件邮箱: ").strip()
    elif opts.args[0].startswith("re_"):
        api_key = opts.args[0].strip()
        mail_from = opts.args[1].strip() if len(opts.args) > 1 else DEFAULT_FROM
        mail_to = opts.args[2].strip() if len(opts.args) > 2 else (DEFAULT_TO or input("请输入告警收件邮箱: ").strip())
    else:
        sys.exit(
            "用法（推荐）：python scripts/setup_mail.py\n"
            "         然后按提示粘贴 API Key（不回显、不进终端历史）\n"
            "或带参数：python scripts/setup_mail.py re_你的Key [发件人] [收件人] [--no-test]"
        )
    if not api_key.startswith("re_"):
        sys.exit("API Key 格式不对，Resend 密钥应以 re_ 开头。")
    # 不打印密钥本身，只打印长度
    print(f"密钥已读取（re_ 开头，共 {len(api_key)} 位，不会打印或写入任何本地文件）")

    print(f"发件人：{mail_from}\n收件人：{mail_to}")
    if opts.no_test:
        print("[跳过] 按 --no-test 要求，不在本机发测试邮件；稍后请在后台点「获取验证码」验证。")
    else:
        send_test(api_key, mail_from, mail_to)
    put_secret("MAIL_API_TOKEN", api_key)
    put_secret("MAIL_FROM", mail_from)
    print("\n全部完成，告警邮件已生效（无需重新部署）。请去收件箱确认能收到测试邮件。")


if __name__ == "__main__":
    main()
