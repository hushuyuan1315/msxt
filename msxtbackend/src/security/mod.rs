pub mod api_guard;
pub mod cache;
pub mod captcha;
pub mod login_lockout;
pub mod mailer;
pub mod rate_limit;
pub mod token;
pub mod turnstile;
#[cfg(test)]
mod sql_guard;

use axum::{extract::ConnectInfo, http::HeaderMap};
use api_guard::OriginPolicy;
use cache::TtlCache;
use mailer::Mailer;
use rate_limit::RateLimiter;
use std::{net::SocketAddr, sync::Arc, time::Duration};

/// 安全与防刷中心：进程内嵌入式 TTL 缓存（moka）+ 滑动窗口限流 + 邮件 + Turnstile
#[derive(Clone)]
pub struct Security {
    pub code_cache: TtlCache,
    pub short_cache: TtlCache,
    pub limiter: Arc<RateLimiter>,
    pub mailer: Mailer,
    pub turnstile_site_key: String,
    pub turnstile_secret: String,
    /// 加密签名验证码的服务器私钥；与 JWT_SECRET 隔离，不落任何服务端存储
    pub captcha_secret: String,
    /// 前端 Origin 白名单策略
    pub origin_policy: OriginPolicy,
}

impl Security {
    /// 使用应用主密钥派生验证码密钥（生产部署必用，避免重启后令牌失效）
    pub fn from_env_with_secret(app_secret: &str) -> Self {
        let mut s = Self::from_env();
        s.captcha_secret = format!("{app_secret}:captcha");
        s
    }

    pub fn from_env() -> Self {
        Self {
            code_cache: TtlCache::new(20_000, Duration::from_secs(300)),
            short_cache: TtlCache::new(20_000, Duration::from_secs(60)),
            limiter: Arc::new(RateLimiter::new()),
            mailer: Mailer::from_env(),
            turnstile_site_key: std::env::var("TURNSTILE_SITE_KEY")
                .unwrap_or_default()
                .trim()
                .to_string(),
            turnstile_secret: std::env::var("TURNSTILE_SECRET")
                .unwrap_or_default()
                .trim()
                .to_string(),
            captcha_secret: std::env::var("CAPTCHA_SECRET")
                .unwrap_or_else(|_| "msxt-local-dev-captcha-secret".into()),
            origin_policy: OriginPolicy::from_env(),
        }
    }
}

/// 提取客户端 IP：CF 边缘写入的 cf-connecting-ip 可信；
/// 本地直连使用 TCP 对端地址，默认不信任可伪造的 X-Forwarded-For
/// （仅显式 TRUST_PROXY=1 时信任代理头）。
pub fn client_ip(headers: &HeaderMap, connect: Option<ConnectInfo<SocketAddr>>) -> String {
    if let Some(ip) = headers
        .get("cf-connecting-ip")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return ip.split(',').next().unwrap_or(ip).to_string();
    }
    if std::env::var("TRUST_PROXY").as_deref() == Ok("1") {
        if let Some(ip) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return ip.split(',').next().unwrap_or(ip).trim().to_string();
        }
    }
    connect
        .map(|c| c.0.ip().to_string())
        .unwrap_or_else(|| "127.0.0.1".into())
}
