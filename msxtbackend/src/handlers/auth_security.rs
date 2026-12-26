//! 登录安全接口：图像验证码、滑块拼图、邮箱验证码登录、Cloudflare Turnstile 状态

use crate::{
    auth::{create_token, AdminAuth},
    db::{get_settings, load_auth_user},
    error::{AppError, Result},
    security::{captcha, client_ip, turnstile, Security},
    state::AppState,
};
use axum::{
    extract::{ConnectInfo, State},
    http::HeaderMap,
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use rand::Rng;
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::json;
use std::net::SocketAddr;

#[derive(Debug, Deserialize)]
pub struct EmailCodeRequest {
    pub email: String,
    pub slide_token: String,
    pub slide_offset: i32,
    pub slide_trace: Vec<[i64; 2]>,
    pub turnstile_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct EmailLoginRequest {
    pub email: String,
    pub code: String,
    pub turnstile_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct BindEmailRequest {
    pub email: String,
    pub code: String,
}

fn valid_email(email: &str) -> bool {
    let email = email.trim();
    let parts: Vec<&str> = email.split('@').collect();
    if parts.len() != 2 || parts[0].len() < 2 || parts[1].len() < 4 || email.len() > 120 {
        return false;
    }
    !email.contains(char::is_whitespace) && parts[1].contains('.')
}

/// GET /api/auth/captcha -> { id, image }（data URI SVG）
pub async fn image_captcha(
    State(state): State<AppState>,
    headers: HeaderMap,
    connect: ConnectInfo<SocketAddr>,
) -> Result<Json<serde_json::Value>> {
    let ip = client_ip(&headers, Some(connect));
    if let Err(secs) = state
        .security
        .limiter
        .check(&format!("captcha:ip:{ip}"), 120, 600)
    {
        return Err(AppError::rate_limited(secs));
    }
    let (id, svg) = captcha::create_image_captcha(&state.security.captcha_secret, &ip);
    let image = format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg.as_bytes()));
    Ok(Json(json!({ "id": id, "image": image })))
}

/// GET /api/auth/slide -> 服务端签发滑块拼图挑战
pub async fn slide_challenge(
    State(state): State<AppState>,
    headers: HeaderMap,
    connect: ConnectInfo<SocketAddr>,
) -> Result<Json<captcha::SlideChallenge>> {
    let ip = client_ip(&headers, Some(connect));
    if let Err(secs) = state
        .security
        .limiter
        .check(&format!("slide:ip:{ip}"), 60, 600)
    {
        return Err(AppError::rate_limited(secs));
    }
    Ok(Json(captcha::create_slide_challenge(
        &state.security.captcha_secret,
        &ip,
    )))
}

async fn check_turnstile(
    security: &Security,
    token: Option<&str>,
    ip: &str,
) -> Result<()> {
    if security.turnstile_secret.is_empty() {
        return Ok(());
    }
    let ok = turnstile::verify(token.unwrap_or(""), &security.turnstile_secret, Some(ip))
        .await
        .unwrap_or(false);
    if !ok {
        return Err(AppError::BadRequest("人机验证失败，请重试".into()));
    }
    Ok(())
}

pub(crate) async fn issue_mail_code(
    state: &AppState,
    security: &Security,
    email: &str,
    payload: &EmailCodeRequest,
    ip: &str,
    require_bound: bool,
) -> Result<()> {
    let limiter = &security.limiter;
    if let Err(secs) = limiter.check(&format!("mail:ip:{ip}"), 15, 3600) {
        return Err(AppError::rate_limited(secs));
    }
    if let Err(secs) = limiter.check("mail:global", 300, 3600) {
        return Err(AppError::rate_limited(secs));
    }
    let email = email.trim().to_lowercase();
    if !valid_email(&email) {
        return Err(AppError::BadRequest("邮箱格式不正确".into()));
    }
    if security.short_cache.exists(&format!("cooldown:{email}")) {
        return Err(AppError::BadRequest("发送过于频繁，请 60 秒后再试".into()));
    }

    // 公开入口只允许给已绑定管理员的邮箱发码，防止被当作开放邮件中继滥用
    if require_bound {
        let exists = state.with_conn(|conn| {
            let n: i64 = conn.query_row(
                "SELECT COUNT(*) FROM users WHERE lower(email) = ?1",
                params![email],
                |r| r.get(0),
            )?;
            Ok(n > 0)
        })?;
        if !exists {
            return Err(AppError::BadRequest("该邮箱未绑定管理员账号".into()));
        }
    }

    if !captcha::verify_slide(
        &security.captcha_secret,
        &payload.slide_token,
        payload.slide_offset,
        &payload.slide_trace,
        ip,
    ) {
        limiter.record_failure(&format!("mail:ip:{ip}"));
        return Err(AppError::BadRequest("滑块验证失败，请重新拖动".into()));
    }
    check_turnstile(security, payload.turnstile_token.as_deref(), ip).await?;

    let code: String = (0..6)
        .map(|_| rand::thread_rng().gen_range(0..10).to_string())
        .collect();
    let title = state.with_conn(get_settings)?.site_title;
    security
        .mailer
        .send_verification_code(&email, &code, &title)
        .await
        .map_err(AppError::BadRequest)?;

    security.code_cache.set(format!("mail:{email}"), &code);
    security.code_cache.set(format!("mailtry:{email}"), "5");
    security.short_cache.set(format!("cooldown:{email}"), "1");
    Ok(())
}

/// POST /api/auth/email/code -> 公开邮箱验证码（仅已绑定邮箱）+ 滑块
pub async fn send_email_code(
    State(state): State<AppState>,
    headers: HeaderMap,
    connect: ConnectInfo<SocketAddr>,
    Json(payload): Json<EmailCodeRequest>,
) -> Result<Json<serde_json::Value>> {
    let ip = client_ip(&headers, Some(connect));
    issue_mail_code(&state, &state.security, &payload.email, &payload, &ip, true).await?;
    Ok(Json(json!({ "ok": true, "message": "验证码已发送，5 分钟内有效" })))
}

/// POST /api/admin/email/bind-code -> 已登录管理员给新邮箱发绑定验证码
pub async fn send_bind_email_code(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    headers: HeaderMap,
    connect: ConnectInfo<SocketAddr>,
    Json(payload): Json<EmailCodeRequest>,
) -> Result<Json<serde_json::Value>> {
    let ip = client_ip(&headers, Some(connect));
    issue_mail_code(&state, &state.security, &payload.email, &payload, &ip, false).await?;
    Ok(Json(json!({ "ok": true })))
}

/// POST /api/auth/email/login -> 邮箱 + 验证码登录
pub async fn login_by_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    connect: ConnectInfo<SocketAddr>,
    Json(payload): Json<EmailLoginRequest>,
) -> Result<Json<serde_json::Value>> {
    let ip = client_ip(&headers, Some(connect));
    let security = &state.security;
    let email = payload.email.trim().to_lowercase();
    if let Err(secs) = security.limiter.check(&format!("emlogin:ip:{ip}"), 20, 900) {
        return Err(AppError::rate_limited(secs));
    }
    if let Err(secs) = security
        .limiter
        .check(&format!("emlogin:mail:{email}"), 10, 900)
    {
        return Err(AppError::rate_limited(secs));
    }
    check_turnstile(security, payload.turnstile_token.as_deref(), &ip).await?;

    let code_key = format!("mail:{email}");
    let expected = security.code_cache.take(&code_key);
    let attempt_key = format!("mailtry:{email}");
    let attempts_left: u32 = security
        .code_cache
        .get(&attempt_key)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if attempts_left <= 1 {
        security.code_cache.del(&code_key);
        security.code_cache.del(&attempt_key);
    } else {
        security.code_cache.set(&attempt_key, (attempts_left - 1).to_string());
    }

    if expected.as_deref() != Some(payload.code.trim()) {
        security.limiter.record_failure(&format!("emlogin:ip:{ip}"));
        return Err(AppError::Unauthorized("验证码错误或已过期".into()));
    }

    let row = state.with_conn(|conn| {
        let id: Option<i64> = conn
            .query_row(
                "SELECT id FROM users WHERE lower(email) = ?1",
                params![email],
                |r| r.get(0),
            )
            .optional()?;
        match id {
            Some(id) => load_auth_user(conn, id),
            None => Ok(None),
        }
    })?;
    let Some(user) = row else {
        return Err(AppError::Unauthorized("该邮箱未绑定管理员账号".into()));
    };
    security.limiter.record_success(&format!("emlogin:ip:{ip}"));
    let token = create_token(&user, &state.jwt_secret)?;
    Ok(Json(json!({ "token": token, "user": user })))
}

/// POST /api/admin/email/bind -> 绑定管理员邮箱
pub async fn bind_email(
    AdminAuth(claims): AdminAuth,
    State(state): State<AppState>,
    Json(payload): Json<BindEmailRequest>,
) -> Result<Json<serde_json::Value>> {
    let email = payload.email.trim().to_lowercase();
    if !valid_email(&email) {
        return Err(AppError::BadRequest("邮箱格式不正确".into()));
    }
    let expected = state
        .security
        .code_cache
        .take(&format!("mail:{email}"))
        .ok_or_else(|| AppError::BadRequest("验证码已过期，请重新获取".into()))?;
    if expected != payload.code.trim() {
        return Err(AppError::BadRequest("验证码不正确".into()));
    }
    state.with_conn(|conn| {
        let exists: i64 = conn.query_row(
            "SELECT COUNT(*) FROM users WHERE lower(email) = ?1 AND id != ?2",
            params![email, claims.sub],
            |r| r.get(0),
        )?;
        if exists > 0 {
            return Err(AppError::BadRequest("该邮箱已被其他账号绑定".into()));
        }
        conn.execute(
            "UPDATE users SET email = ?1 WHERE id = ?2",
            params![email, claims.sub],
        )?;
        let user = load_auth_user(conn, claims.sub)?
            .ok_or_else(|| AppError::Unauthorized("账号不存在".into()))?;
        let token = create_token(&user, &state.jwt_secret)?;
        Ok(Json(json!({ "ok": true, "email": email, "token": token, "user": user })))
    })
}

/// GET /api/auth/security/status -> 只暴露公钥与非敏感开关
pub async fn security_status(State(state): State<AppState>) -> Result<Json<serde_json::Value>> {
    Ok(Json(json!({
        "image_captcha": true,
        "slide_captcha": true,
        "mail_enabled": state.security.mailer.enabled(),
        "turnstile_site_key": state.security.turnstile_site_key,
    })))
}
