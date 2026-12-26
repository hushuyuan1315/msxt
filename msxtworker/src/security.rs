//! Workers 侧安全层：JWT、Argon2id 密码、无状态验证码令牌、Origin 白名单、登录锁定。
//! 全部 `#![forbid(unsafe_code)]`，所有 SQL 均参数化。

use crate::d1::{integer, text, D1Repo};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::Utc;
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use serde_json::{json, Value};
use sha2::Sha256;
use wasm_bindgen::JsCast;
use worker::{kv::KvStore, send::SendWrapper};

type HmacSha256 = Hmac<Sha256>;

// 单条语句累加登录来源与账号失败次数：5 次临时锁 5 小时（18000 秒），第 7 次硬锁
const LOCK_FAILURE_SQL: &str = r#"
INSERT INTO login_lockouts(scope, failures, locked_until, hard_locked, updated_at)
SELECT ?1, 1, 0, 0, ?3
UNION ALL SELECT ?2, 1, 0, 0, ?3 WHERE ?2 <> '' AND ?2 <> ?1
ON CONFLICT(scope) DO UPDATE SET
  failures = failures + 1,
  locked_until = CASE WHEN failures + 1 >= 7 THEN 0
                      WHEN failures + 1 >= 5 THEN ?3 + 18000 ELSE 0 END,
  hard_locked = MAX(hard_locked, failures + 1 >= 7),
  updated_at = ?3
"#;

#[derive(Debug)]
pub struct AppError {
    pub status: StatusCode,
    pub message: String,
}

impl AppError {
    pub fn bad(msg: impl Into<String>) -> Self {
        Self { status: StatusCode::BAD_REQUEST, message: msg.into() }
    }
    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self { status: StatusCode::UNAUTHORIZED, message: msg.into() }
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self { status: StatusCode::FORBIDDEN, message: msg.into() }
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self { status: StatusCode::NOT_FOUND, message: msg.into() }
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self { status: StatusCode::CONFLICT, message: msg.into() }
    }
    pub fn rate_limited(secs: i64) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            message: format!("操作过于频繁，请 {secs} 秒后再试"),
        }
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        Self { status: StatusCode::INTERNAL_SERVER_ERROR, message: msg.into() }
    }
    /// 免费额度保护：拒绝写入/读取，避免继续消耗 R2 额度
    pub fn quota_exceeded(msg: impl Into<String>) -> Self {
        Self { status: StatusCode::INSUFFICIENT_STORAGE, message: msg.into() }
    }
}

impl From<axum::http::Error> for AppError {
    fn from(e: axum::http::Error) -> Self { AppError::internal(e.to_string()) }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

pub type ApiResult<T> = Result<T, AppError>;

#[derive(Clone)]
pub struct AppState {
    pub db: std::sync::Arc<D1Repo>,
    pub bucket: Option<SendWrapper<worker::Bucket>>,
    pub kv: SendWrapper<KvStore>,
    pub jwt_secret: String,
    /// 高熵管理入口前缀（由 wrangler.toml [vars] ADMIN_ENTRY 注入，示例 /your-secret-entry）。
    /// 所有认证与管理 API 只挂载在此前缀下，公开域名不留任何可猜测的后台路径。
    pub admin_entry: String,
    pub allowed_origins: Vec<String>,
    pub allow_no_origin: bool,
    pub turnstile_site_key: String,
    pub turnstile_secret: String,
    pub mail_api_token: String,
    pub mail_from: String,
}

fn valid_secret(value: &str) -> bool {
    value.trim().len() >= 32 && value.trim() != "msxt-dev-insecure-secret-change-me"
}

impl AppState {
    pub fn from_env(env: &worker::Env) -> ApiResult<Self> {
        let origins = env
            .var("ALLOWED_ORIGINS")
            .map(|v| v.to_string())
            .unwrap_or_default();
        let allowed_origins: Vec<String> = origins
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let allow_no_origin = allowed_origins.is_empty();
        let secret = env
            .secret("JWT_SECRET")
            .map(|v| v.to_string())
            .ok()
            .filter(|v| valid_secret(v))
            .ok_or_else(|| AppError::internal("JWT_SECRET 配置缺失或无效"))?;
        Ok(Self {
            db: std::sync::Arc::new(D1Repo::new(env.d1("DB").expect("D1 binding 'DB' required"))),
            bucket: env.bucket("BUCKET").ok().map(SendWrapper::new),
            kv: SendWrapper::new(env.kv("SECURITY_KV").expect("KV binding 'SECURITY_KV' required")),
            jwt_secret: secret,
            admin_entry: env
                .var("ADMIN_ENTRY")
                .ok()
                .map(|v| v.to_string().trim().trim_end_matches('/').to_string())
                .filter(|v| v.starts_with('/') && v.len() >= 8)
                .unwrap_or_else(|| "/change-me-admin-entry".to_string()),
            allowed_origins,
            allow_no_origin,
            turnstile_site_key: env.var("TURNSTILE_SITE_KEY").map(|v| v.to_string()).unwrap_or_default(),
            turnstile_secret: env.secret("TURNSTILE_SECRET").map(|v| v.to_string()).unwrap_or_default(),
            mail_api_token: env.secret("MAIL_API_TOKEN").map(|v| v.to_string()).unwrap_or_default(),
            mail_from: env.secret("MAIL_FROM").map(|v| v.to_string()).unwrap_or_default(),
        })
    }

    pub fn mail_enabled(&self) -> bool {
        !self.mail_api_token.is_empty() && !self.mail_from.is_empty()
    }

    pub fn check_origin(&self, headers: &HeaderMap, method: &axum::http::Method) -> ApiResult<()> {
        if matches!(method, &axum::http::Method::GET | &axum::http::Method::HEAD | &axum::http::Method::OPTIONS) {
            return Ok(());
        }
        let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()).unwrap_or("");
        if origin.is_empty() {
            if self.allow_no_origin {
                return Ok(());
            }
            return Err(AppError::forbidden("缺少可信来源"));
        }
        if self.allowed_origins.iter().any(|o| o == origin) {
            return Ok(());
        }
        Err(AppError::forbidden("来源不被允许"))
    }
}

pub fn client_ip(headers: &HeaderMap) -> String {
    headers
        .get("cf-connecting-ip")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| "127.0.0.1".into())
}

/// 浏览器短指纹（FNV-1a），与 IP 一起构成短时免重复 Turnstile 校验的 KV 键
pub fn client_ua(headers: &HeaderMap) -> String {
    let ua = headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("");
    let mut h: u64 = 0xcbf29ce484222325;
    for b in ua.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

// ---------- JWT (HS256) ----------

fn b64_encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(s).ok()
}

fn hmac_sign(data: &str, secret: &str) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
    mac.update(data.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Clone)]
pub struct Claims {
    pub sub: i64,
    pub username: String,
    pub display_name: String,
    pub exp: usize,
}

pub fn create_token(claims: &Claims, secret: &str) -> String {
    let head = b64_encode(br#"{"alg":"HS256","typ":"JWT"}"#);
    let body = b64_encode(
        serde_json::to_vec(&json!({
            "sub": claims.sub, "username": claims.username,
            "display_name": claims.display_name, "exp": claims.exp
        }))
        .unwrap_or_default()
        .as_slice(),
    );
    let signing = format!("{head}.{body}");
    let sig = b64_encode(&hmac_sign(&signing, secret));
    format!("{signing}.{sig}")
}

pub fn decode_token(token: &str, secret: &str) -> Option<Claims> {
    let mut parts = token.split('.');
    let head = parts.next()?;
    let body = parts.next()?;
    let sig = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let expected = hmac_sign(&format!("{head}.{body}"), secret);
    let got = b64_decode(sig)?;
    if !constant_eq(&expected, &got) {
        return None;
    }
    let head_json: Value = serde_json::from_slice(&b64_decode(head)?).ok()?;
    if head_json.get("alg")?.as_str()? != "HS256" {
        return None;
    }
    let v: Value = serde_json::from_slice(&b64_decode(body)?).ok()?;
    let exp = v.get("exp")?.as_u64()? as usize;
    if exp <= Utc::now().timestamp() as usize {
        return None;
    }
    Some(Claims {
        sub: v.get("sub")?.as_i64()?,
        username: v.get("username")?.as_str()?.to_string(),
        display_name: v.get("display_name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        exp,
    })
}

pub async fn require_admin(state: &AppState, headers: &HeaderMap) -> ApiResult<Claims> {
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| AppError::unauthorized("请先登录"))?;
    let token = auth
        .strip_prefix("Bearer ")
        .or_else(|| auth.strip_prefix("bearer "))
        .ok_or_else(|| AppError::unauthorized("认证格式错误"))?
        .trim();
    let claims = decode_token(token, &state.jwt_secret).ok_or_else(|| AppError::unauthorized("登录已过期"))?;
    let exists: Option<Value> = state
        .db
        .first("SELECT id FROM users WHERE id = ?1", &[integer(claims.sub)])
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    if exists.is_none() {
        return Err(AppError::unauthorized("账号不存在，请重新登录"));
    }
    Ok(claims)
}

// ---------- Argon2id（低内存参数，适配 Workers Free 10ms CPU 限额） ----------

fn argon2() -> Argon2<'static> {
    // 512 KiB / 2 passes / 1 lane：本地实测 WASM 约 2~4ms；由 WAF + 登录锁定补偿
    let params = Params::new(512, 2, 1, None).expect("valid argon2 params");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

pub fn hash_password(password: &str) -> ApiResult<String> {
    let salt = SaltString::generate(&mut OsRng);
    argon2()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::internal(format!("密码加密失败: {e}")))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    // 兼容本地默认高参数哈希的验证（其参数写在 PHC 字符串中）
    let low = argon2();
    if low.verify_password(password.as_bytes(), &parsed).is_ok() {
        return true;
    }
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

// ---------- 无状态加密令牌（图像验证码 / 滑块，0 次 KV 读写） ----------

fn token_key(secret: &str) -> String {
    format!("{secret}:captcha-v1")
}

pub fn seal_token(payload: &Value, secret: &str) -> String {
    let mut iv = [0u8; 12];
    OsRng.fill_bytes(&mut iv);
    let key = hmac_sign("seal-key", &token_key(secret));
    let plain = serde_json::to_vec(payload).unwrap_or_default();
    let mut cipher = vec![0u8; plain.len()];
    for (i, b) in plain.iter().enumerate() {
        cipher[i] = b ^ key[i % key.len()] ^ iv[i % iv.len()];
    }
    let mut mac = HmacSha256::new_from_slice(&key).expect("hmac key");
    mac.update(&iv);
    mac.update(&cipher);
    let tag = mac.finalize().into_bytes();
    let mut blob = Vec::with_capacity(iv.len() + tag.len() + cipher.len());
    blob.extend_from_slice(&iv);
    blob.extend_from_slice(&tag);
    blob.extend_from_slice(&cipher);
    b64_encode(&blob)
}

pub fn open_token(token: &str, secret: &str) -> Option<Value> {
    let blob = b64_decode(token)?;
    if blob.len() < 44 {
        return None;
    }
    let (iv, rest) = blob.split_at(12);
    let (tag, cipher) = rest.split_at(32);
    let key = hmac_sign("seal-key", &token_key(secret));
    let mut mac = HmacSha256::new_from_slice(&key).ok()?;
    mac.update(iv);
    mac.update(cipher);
    if !constant_eq(&mac.finalize().into_bytes(), tag) {
        return None;
    }
    let plain: Vec<u8> = cipher
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ key[i % key.len()] ^ iv[i % iv.len()])
        .collect();
    serde_json::from_slice(&plain).ok()
}

pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

// ---------- 登录锁定（5 次 5 小时 / 7 次硬锁） ----------

pub async fn check_lock(state: &AppState, scope: &str) -> ApiResult<()> {
    let row: Option<Value> = state
        .db
        .first("SELECT * FROM login_lockouts WHERE scope = ?1", &[text(scope)])
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    let Some(row) = row else { return Ok(()) };
    let hard = row.get("hard_locked").and_then(|v| v.as_i64()).unwrap_or(0) > 0;
    let until = row.get("locked_until").and_then(|v| v.as_i64()).unwrap_or(0);
    if hard {
        return Err(AppError::forbidden("账号已硬锁定，请通过带外维护方式解除锁定"));
    }
    let now = Utc::now().timestamp();
    if until > now {
        return Err(AppError::rate_limited(until - now));
    }
    Ok(())
}

/// 账号维度锁定键：确保换 IP 或改走邮箱验证码也无法绕过硬锁
pub fn account_scope(username: &str) -> String {
    format!("account:{}", username.trim().to_lowercase())
}

pub async fn record_failure(state: &AppState, scope: &str, account: Option<&str>) -> ApiResult<()> {
    let account = account.filter(|u| !u.trim().is_empty()).map(account_scope).unwrap_or_default();
    state.db.run(LOCK_FAILURE_SQL,
        &[text(scope), text(&account), integer(Utc::now().timestamp())])
        .await.map_err(|e| AppError::internal(e.to_string()))?;
    Ok(())
}

pub async fn clear_failures(state: &AppState, scope: &str) -> ApiResult<()> {
    state
        .db
        .run("DELETE FROM login_lockouts WHERE scope = ?1", &[text(scope)])
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    Ok(())
}

// ---------- 邮件通知（Resend HTTP API，WASM 兼容） ----------

#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = fetch)]
    fn js_fetch_impl(url: &str, init: js_sys::Object) -> js_sys::Promise;
}

#[worker::send]
async fn js_post(
    url: &str,
    auth: Option<&str>,
    content_type: &str,
    body: &str,
) -> ApiResult<(u16, String)> {
    let init = js_sys::Object::new();
    js_sys::Reflect::set(&init, &"method".into(), &"POST".into()).map_err(|e| AppError::internal(format!("{e:?}")))?;
    let headers = js_sys::Object::new();
    if let Some(token) = auth {
        js_sys::Reflect::set(&headers, &"Authorization".into(), &format!("Bearer {token}").into()).map_err(|e| AppError::internal(format!("{e:?}")))?;
    }
    js_sys::Reflect::set(&headers, &"Content-Type".into(), &content_type.into()).map_err(|e| AppError::internal(format!("{e:?}")))?;
    js_sys::Reflect::set(&init, &"headers".into(), &headers).map_err(|e| AppError::internal(format!("{e:?}")))?;
    js_sys::Reflect::set(&init, &"body".into(), &body.into()).map_err(|e| AppError::internal(format!("{e:?}")))?;
    let promise = js_fetch_impl(url, init);
    let response = wasm_bindgen_futures::JsFuture::from(promise).await.map_err(|e| AppError::internal(format!("外部请求失败: {e:?}")))?;
    let status = js_sys::Reflect::get(&response, &"status".into()).ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as u16;
    let text_fn = js_sys::Reflect::get(&response, &"text".into())
        .ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok());
    let text = match text_fn.and_then(|f| f.call0(&response).ok())
        .and_then(|p| p.dyn_into::<js_sys::Promise>().ok())
    {
        Some(promise) => wasm_bindgen_futures::JsFuture::from(promise).await
            .ok().and_then(|v| v.as_string()).unwrap_or_default(),
        None => String::new(),
    };
    Ok((status, text))
}

#[worker::send]
pub async fn send_html_mail(state: &AppState, to: &str, subject: &str, html: &str, text: &str) -> ApiResult<()> {
    if !state.mail_enabled() {
        return Err(AppError::bad("邮件服务未配置，请设置 MAIL_API_TOKEN 与 MAIL_FROM"));
    }
    let body = json!({
        "from": state.mail_from,
        "to": [to],
        "subject": subject,
        "html": html,
        "text": text,
    });
    let (status, _) = js_post(
        "https://api.resend.com/emails",
        Some(&state.mail_api_token),
        "application/json",
        &serde_json::to_string(&body).unwrap_or_default(),
    ).await?;
    if status >= 400 {
        return Err(AppError::internal(format!("邮件发送失败 ({status})")));
    }
    Ok(())
}

/// Turnstile 服务端二次校验（视频里强调「前端放了组件 ≠ 防住了，后台一定要再校验一次」）
/// 未配置 TURNSTILE_SECRET 时自动放行；配置后强制校验，失败即拒绝。
#[worker::send]
pub async fn verify_turnstile(state: &AppState, token: &str, ip: &str, ua: &str) -> ApiResult<()> {
    if state.turnstile_secret.is_empty() {
        return Ok(());
    }
    // 极致省流：同一 IP + 浏览器 5 分钟内已通过一次 Turnstile 即复用结论，
    // 不再发起 /siteverify 外部 fetch（不额外耗 Workers 请求）。
    // 图像验证码、来源白名单、5 小时/7 次登录锁定仍每次严格执行。
    let cache_key = format!("ts-ok:{ip}:{ua}");
    // 30 分钟：兼顾 KV 最终一致性与边缘缓存延迟，个人后台只需极少数 /siteverify
    if let Ok(Some(_)) = state.kv.get(&cache_key).text().await {
        return Ok(());
    }
    if token.trim().is_empty() {
        return Err(AppError::forbidden("请先完成人机验证"));
    }
    let form = format!(
        "secret={}&response={}&remoteip={}",
        urlencoding_simple(&state.turnstile_secret),
        urlencoding_simple(token.trim()),
        urlencoding_simple(ip),
    );
    let (status, text) = js_post(
        "https://challenges.cloudflare.com/turnstile/v0/siteverify",
        None,
        "application/x-www-form-urlencoded",
        &form,
    ).await?;
    if status >= 400 {
        return Err(AppError::forbidden("人机验证服务异常，请稍后再试"));
    }
    let ok: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if ok.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
        if let Ok(builder) = state.kv.put(&cache_key, "1") {
            let _ = builder.expiration_ttl(1800).execute().await;
        }
        Ok(())
    } else {
        Err(AppError::forbidden("人机验证未通过，请重试"))
    }
}

fn urlencoding_simple(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_invalid_config() {
        assert!(!valid_secret(""));
        assert!(!valid_secret("short"));
        assert!(!valid_secret(" msxt-dev-insecure-secret-change-me "));
        assert!(valid_secret(&"x".repeat(32)));
    }

    #[test]
    fn jwt_roundtrip() {
        let claims = Claims {
            sub: 1,
            username: "admin".into(),
            display_name: "星途".into(),
            exp: (Utc::now() + chrono::Duration::days(7)).timestamp() as usize,
        };
        let token = create_token(&claims, "test-secret");
        let decoded = decode_token(&token, "test-secret").expect("valid token");
        assert_eq!(decoded.sub, 1);
        assert_eq!(decoded.username, "admin");
        assert!(decode_token(&token, "wrong-secret").is_none());
    }

    #[test]
    fn print_migration_hash() {
        if let Ok(pw) = std::env::var("MSXT_TMP_PASSWORD") {
            println!("MIGRATION_HASH={}", hash_password(&pw).expect("hash"));
        }
    }
}
