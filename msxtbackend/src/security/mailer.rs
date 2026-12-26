//! 163 / 任意 SMTP 邮件发送（465 隐式 TLS，配置仅来自本地 .env）
//! 部署到 Cloudflare Workers 时改为 Resend / Cloudflare Email Routing 等 HTTP API，
//! 因为 Workers WASM 内不能建立原生 SMTP TCP 连接。

use lettre::{
    message::{Mailbox, MultiPart, SinglePart},
    transport::smtp::authentication::Credentials,
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
};

#[derive(Clone)]
pub struct Mailer {
    transport: Option<AsyncSmtpTransport<Tokio1Executor>>,
    from: String,
    enabled: bool,
}

impl Mailer {
    pub fn from_env() -> Self {
        let host = std::env::var("MAIL_HOST").unwrap_or_default().trim().to_string();
        let port = std::env::var("MAIL_PORT")
            .ok()
            .and_then(|v| v.trim().parse::<u16>().ok())
            .unwrap_or(465);
        let user = std::env::var("MAIL_USER").unwrap_or_default().trim().to_string();
        let password = std::env::var("MAIL_PASSWORD").unwrap_or_default().to_string();
        let from = std::env::var("MAIL_FROM")
            .unwrap_or_else(|_| user.clone())
            .trim()
            .to_string();

        if host.is_empty() || user.is_empty() || password.is_empty() {
            tracing::warn!("SMTP 未配置完整，邮箱验证码登录已禁用");
            return Self {
                transport: None,
                from,
                enabled: false,
            };
        }

        let transport = AsyncSmtpTransport::<Tokio1Executor>::relay(&host)
            .and_then(|b| {
                Ok(b.port(port)
                    .credentials(Credentials::new(user.clone(), password))
                    .build())
            })
            .map_err(|e| {
                tracing::warn!("SMTP 客户端初始化失败: {e}");
            })
            .ok();
        let enabled = transport.is_some();
        Self {
            transport,
            from,
            enabled,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub async fn send_verification_code(&self, to: &str, code: &str, site_title: &str) -> Result<(), String> {
        let Some(transport) = &self.transport else {
            return Err("邮件服务未配置，请联系管理员".into());
        };
        let from: Mailbox = self
            .from
            .parse()
            .map_err(|e| format!("发件人地址无效: {e}"))?;
        let to_mailbox: Mailbox = to
            .parse()
            .map_err(|_| "收件人邮箱格式不正确".to_string())?;
        let subject = format!("{site_title} · 邮箱登录验证码");
        let text = format!(
            "【{site_title}】你的管理后台登录验证码是：{code}\n（可直接选中复制：{code}）\n\n验证码 5 分钟内有效，仅可使用一次，请勿转发给他人。\n如非本人操作，请直接忽略此邮件。"
        );
        let now = chrono::Utc::now().format("%Y-%m-%d %H:%M").to_string();
        let html = format!(
            r###"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head>
<body style="margin:0;padding:0;background:#f4f5f7;font-family:-apple-system,BlinkMacSystemFont,'PingFang SC','Microsoft YaHei',sans-serif;">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="background:#f4f5f7;padding:32px 16px;">
<tr><td align="center">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="max-width:520px;background:#ffffff;border-radius:16px;border:1px solid #e8eaed;box-shadow:0 10px 30px rgba(15,23,42,0.06);">
<tr><td style="background:#0f172a;padding:24px 32px;color:#ffffff;border-radius:16px 16px 0 0;">
<div style="font-size:20px;font-weight:700;letter-spacing:0.5px;">✦ {site_title}</div>
<div style="font-size:12px;color:#94a3b8;margin-top:5px;">安全中心 · 邮箱登录验证</div>
</td></tr>
<tr><td style="padding:32px;">
<div style="font-size:20px;font-weight:700;color:#0f172a;margin-bottom:10px;">邮箱登录验证码</div>
<p style="margin:0 0 24px;font-size:14px;line-height:1.75;color:#475569;">你好，你正在登录 <strong style="color:#0f172a;">{site_title}</strong> 管理后台，请输入下方 6 位验证码完成身份验证。</p>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="margin:0 auto 10px;">
<tr><td align="center">
<div style="display:inline-block;min-width:260px;padding:16px 22px;background:#f8fafc;border:1px dashed #cbd5e1;border-radius:12px;text-align:center;">
<span style="display:inline-block;font-size:34px;font-weight:700;letter-spacing:8px;padding-left:8px;line-height:1.2;color:#1d4ed8;font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;user-select:all;-webkit-user-select:all;">{code}</span>
</div>
</td></tr>
</table>
<p style="text-align:center;margin:0 0 26px;font-size:12.5px;color:#64748b;">点击或选中即可<strong style="color:#0f172a;">复制验证码</strong> · <strong style="color:#0f172a;">5 分钟</strong> 内有效，仅可使用一次</p>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="border-top:1px solid #eef0f3;">
<tr><td style="padding-top:18px;font-size:12px;line-height:1.9;color:#94a3b8;">
• 请勿将验证码转发或告知他人<br>
• 若非本人操作，请直接忽略此邮件，账号仍然安全
</td></tr>
</table>
</td></tr>
<tr><td style="background:#fafafa;border-top:1px solid #eef0f3;padding:14px 32px;text-align:center;font-size:11px;color:#94a3b8;border-radius:0 0 16px 16px;">此邮件由 {site_title} 系统自动发送，请勿回复 · {now}</td></tr>
</table>
</td></tr></table>
</body></html>"###
        );
        let email = Message::builder()
            .from(from)
            .to(to_mailbox)
            .subject(subject)
            .multipart(
                MultiPart::alternative()
                    .singlepart(SinglePart::plain(text))
                    .singlepart(SinglePart::html(html)),
            )
            .map_err(|e| format!("构造邮件失败: {e}"))?;
        transport
            .send(email)
            .await
            .map_err(|e| {
                tracing::error!("SMTP 发送失败: {e}");
                "验证码邮件发送失败，请稍后重试".to_string()
            })?;
        Ok(())
    }
}
