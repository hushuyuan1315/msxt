//! 管理端 API：认证、安全验证码、站点设置与全部内容 CRUD。

use crate::d1::{integer, text, D1Type, COMMENT_SELECT, POST_SELECT};
use crate::public::{
    fix_post, fix_posts, now_rfc3339, publish_public_snapshot, published_snapshot_meta,
    settings_public, werr,
};
use crate::security::{
    account_scope, check_lock, clear_failures, client_ip, client_ua, create_token,
    hash_password, now_ms,
    open_token, record_failure, require_admin, seal_token, send_html_mail, verify_password,
    verify_turnstile, AppError, AppState, ApiResult, Claims,
};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use chrono::Utc;
use rand_core::{OsRng, RngCore};
use serde_json::{json, Value};
use std::collections::HashMap;

fn auth_user(row: &Value) -> Value {
    let email = row.get("email").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
    json!({
        "id": row.get("id").and_then(|v| v.as_i64()).unwrap_or(0),
        "username": row.get("username").and_then(|v| v.as_str()).unwrap_or(""),
        "display_name": row.get("display_name").and_then(|v| v.as_str()).unwrap_or(""),
        "must_change_password": row.get("must_change_password").and_then(|v| v.as_i64()).unwrap_or(0) != 0,
        "email_bound": email.is_some(),
        "email": email,
    })
}

fn token_for(user: &Value, state: &AppState) -> String {
    create_token(
        &Claims {
            sub: user.get("id").and_then(|v| v.as_i64()).unwrap_or(1),
            username: user.get("username").and_then(|v| v.as_str()).unwrap_or("admin").into(),
            display_name: user.get("display_name").and_then(|v| v.as_str()).unwrap_or("").into(),
            exp: (Utc::now() + chrono::Duration::days(7)).timestamp() as usize,
        },
        &state.jwt_secret,
    )
}

// ---------- 点阵 SVG 图像验证码（行内连续笔画，无明文 <text>） ----------

const GLYPHS: [&[&str]; 10] = [
    &["01110", "10001", "10011", "10101", "11001", "10001", "01110"],
    &["00100", "01100", "00100", "00100", "00100", "00100", "01110"],
    &["01110", "10001", "00001", "00110", "01000", "10000", "11111"],
    &["11110", "00001", "00001", "01110", "00001", "00001", "11110"],
    &["00010", "00110", "01010", "10010", "11111", "00010", "00010"],
    &["11111", "10000", "11110", "00001", "00001", "10001", "01110"],
    &["00110", "01000", "10000", "11110", "10001", "10001", "01110"],
    &["11111", "00001", "00010", "00100", "01000", "01000", "01000"],
    &["01110", "10001", "10001", "01110", "10001", "10001", "01110"],
    &["01110", "10001", "10001", "01111", "00001", "00010", "01100"],
];

fn random_digits(n: usize) -> String {
    let mut buf = [0u8; 16];
    OsRng.fill_bytes(&mut buf);
    buf.iter().take(n).map(|b| char::from(b'0' + (b % 10))).collect()
}

fn captcha_svg(code: &str) -> String {
    let mut rects = String::new();
    let step = 4.4f64;
    for (ci, ch) in code.chars().enumerate() {
        let idx = ch.to_digit(10).unwrap_or(0) as usize;
        let glyph = GLYPHS[idx];
        let x0 = 12.0 + ci as f64 * 32.0;
        let mut r = [0u8; 16];
        OsRng.fill_bytes(&mut r);
        let skew = (r[0] as f64 / 255.0 - 0.5) * 6.0;
        for (row, line) in glyph.iter().enumerate() {
            let mut col = 0;
            while col < 5 {
                if line.as_bytes()[col] == b'1' {
                    let start = col;
                    while col < 5 && line.as_bytes()[col] == b'1' {
                        col += 1;
                    }
                    let x = x0 + start as f64 * step + skew * (3.5 - row as f64) / 7.0;
                    let y = 10.0 + row as f64 * step;
                    rects.push_str(&format!(
                        "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{}\" height=\"{step:.1}\" rx=\"0.6\" fill=\"#1f2937\"/>",
                        (col - start) as f64 * step
                    ));
                } else {
                    col += 1;
                }
            }
        }
    }
    let mut r = [0u8; 32];
    OsRng.fill_bytes(&mut r);
    let mut decor = String::new();
    for _ in 0..2 {
        let x1 = 10 + (r[0] as usize % 110);
        let y1 = 8 + (r[1] as usize % 34);
        let x2 = 10 + (r[2] as usize % 110);
        let y2 = 8 + (r[3] as usize % 34);
        decor.push_str(&format!("<line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"#9ca3af\" stroke-width=\"0.8\" opacity=\"0.22\"/>"));
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"150\" height=\"50\" viewBox=\"0 0 150 50\"><rect width=\"150\" height=\"50\" rx=\"6\" fill=\"#f8fafc\"/>{decor}{rects}</svg>"
    )
}

#[worker::send]
pub async fn image_captcha(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    let code = random_digits(4);
    let token = seal_token(&json!({"kind":"img","code":code,"ip":ip,"exp":now_ms()+300_000}), &state.jwt_secret);
    let image = format!("data:image/svg+xml;base64,{}", STANDARD.encode(captcha_svg(&code).as_bytes()));
    Ok(Json(json!({ "id": token, "image": image })))
}

#[worker::send]
pub async fn slide_challenge(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    let width = 300i64;
    let height = 150i64;
    let piece_size = 42i64;
    let mut r = [0u8; 8];
    OsRng.fill_bytes(&mut r);
    let offset = 40 + (r[0] as i64 % (width - piece_size - 60));
    let token = seal_token(&json!({"kind":"slide","offset":offset,"ip":ip,"exp":now_ms()+300_000}), &state.jwt_secret);
    let background = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\"><defs><linearGradient id=\"g\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\"><stop offset=\"0\" stop-color=\"#eef2ff\"/><stop offset=\"1\" stop-color=\"#e0f2fe\"/></linearGradient></defs><rect width=\"{width}\" height=\"{height}\" fill=\"url(#g)\"/><circle cx=\"60\" cy=\"45\" r=\"22\" fill=\"#c7d2fe\" opacity=\".8\"/><circle cx=\"225\" cy=\"105\" r=\"30\" fill=\"#bae6fd\" opacity=\".8\"/><path d=\"M20 120 Q120 70 280 30\" stroke=\"#a5b4fc\" stroke-width=\"3\" fill=\"none\" opacity=\".7\"/><rect x=\"{offset}\" y=\"52\" width=\"{piece_size}\" height=\"{piece_size}\" rx=\"6\" fill=\"#6366f1\" opacity=\".35\"/></svg>"
    );
    let piece = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{piece_size}\" height=\"{piece_size}\" viewBox=\"0 0 {piece_size} {piece_size}\"><rect x=\"1\" y=\"1\" width=\"{}\" height=\"{}\" rx=\"6\" fill=\"#4f46e5\" stroke=\"#fff\" stroke-width=\"2\"/><path d=\"M12 21 L21 12 L30 21\" stroke=\"#fff\" stroke-width=\"2\" fill=\"none\"/></svg>",
        piece_size - 2, piece_size - 2
    );
    Ok(Json(json!({ "token": token, "background": background, "piece": piece, "width": width, "height": height, "piece_size": piece_size, "piece_y": 52 })))
}

fn verify_slide(state: &AppState, token: &str, offset: i64, trace: Option<&Value>, ip: &str) -> ApiResult<()> {
    let data = open_token(token, &state.jwt_secret).ok_or_else(|| AppError::bad("滑块挑战已失效，请重试"))?;
    if data.get("ip").and_then(|v| v.as_str()) != Some(ip) || data.get("exp").and_then(|v| v.as_i64()).unwrap_or(0) < now_ms() {
        return Err(AppError::bad("滑块挑战已失效，请重试"));
    }
    let target = data.get("offset").and_then(|v| v.as_i64()).unwrap_or(-1);
    if (offset - target).abs() > 8 {
        return Err(AppError::bad("滑块位置不正确，请重试"));
    }
    if let Some(pts) = trace.and_then(|v| v.as_array()) {
        if pts.len() < 3 {
            return Err(AppError::bad("请拖动滑块完成验证"));
        }
        let steps: Vec<i64> = pts.windows(2).map(|w| {
            let a = w[0].as_array().and_then(|x| x.get(0)).and_then(|v| v.as_i64()).unwrap_or(0);
            let b = w[1].as_array().and_then(|x| x.get(0)).and_then(|v| v.as_i64()).unwrap_or(0);
            (b - a).abs()
        }).collect();
        if steps.len() >= 5 && steps.iter().all(|&d| d == steps[0]) {
            return Err(AppError::bad("验证未通过，请重试"));
        }
    }
    Ok(())
}

fn verify_image_captcha(state: &AppState, id: &str, code: &str, ip: &str) -> ApiResult<()> {
    let data = open_token(id, &state.jwt_secret).ok_or_else(|| AppError::bad("验证码已失效，请刷新重试"))?;
    if data.get("exp").and_then(|v| v.as_i64()).unwrap_or(0) < now_ms()
        || data.get("ip").and_then(|v| v.as_str()) != Some(ip)
        || !data.get("code").and_then(|v| v.as_str()).unwrap_or("").eq_ignore_ascii_case(code.trim())
    {
        return Err(AppError::bad("验证码不正确或已过期"));
    }
    Ok(())
}

async fn send_mail(state: &AppState, to: &str, code: &str, subject: &str) -> ApiResult<()> {
    if !state.mail_enabled() {
        return Err(AppError::bad("邮件服务未配置，请先在 Cloudflare 设置 MAIL_API_TOKEN 与 MAIL_FROM"));
    }
    send_html_mail(
        state,
        to,
        subject,
        &format!("<div style=\"font-family:sans-serif;padding:24px;background:#0f172a;color:#f8fafc;border-radius:12px\"><h2>码上星途 · 验证码</h2><p style=\"font-size:28px;letter-spacing:8px;font-weight:700;color:#818cf8;user-select:all\">{}</p><p>5 分钟内有效，请勿转发。</p></div>", code),
        &format!("码上星途验证码：{}\n5 分钟内有效，请勿转发。", code),
    ).await
}

async fn issue_mail_code(state: &AppState, email: &str, ip: &str, require_bound: bool) -> ApiResult<()> {
    let email = email.trim().to_lowercase();
    if !email.contains('@') || email.len() > 120 { return Err(AppError::bad("邮箱格式不正确")); }
    // 60 秒 IP 冷却：避免刷验证码消耗 Resend 额度
    let cool = state.kv.get(&format!("mail-ip:{ip}")).text().await.map_err(|e| AppError::internal(e.to_string()))?;
    if cool.is_some() {
        return Err(AppError::rate_limited(60));
    }
    if require_bound {
        let row: Option<Value> = state.db.first("SELECT id, username FROM users WHERE lower(email) = ?1", &[text(&email)]).await.map_err(werr)?;
        let Some(row) = row else { return Err(AppError::bad("该邮箱未绑定管理员账号")); };
        // 账号被锁定时不再发验证码
        if let Some(username) = row.get("username").and_then(|v| v.as_str()) {
            check_lock(state, &account_scope(username)).await?;
        }
    }
    let mut r = [0u8; 8];
    OsRng.fill_bytes(&mut r);
    let code: String = (0..6).map(|i| char::from(b'0' + (r[i] % 10))).collect();
    // 覆盖旧验证码，避免同一邮箱堆积多份有效码；未使用则 300 秒后由 KV 自动清理
    let _ = state.kv.delete(&format!("mail:{email}")).await;
    state.kv.put(&format!("mail:{email}"), code.clone()).map_err(|e| AppError::internal(e.to_string()))?.expiration_ttl(300).execute().await.map_err(|e| AppError::internal(e.to_string()))?;
    state.kv.put(&format!("mail-ip:{ip}"), "1").map_err(|e| AppError::internal(e.to_string()))?.expiration_ttl(60).execute().await.map_err(|e| AppError::internal(e.to_string()))?;
    send_mail(state, &email, &code, "码上星途 · 登录验证码").await
}

#[worker::send]
pub async fn send_email_code(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<Value>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    let email = p.get("email").and_then(|v| v.as_str()).unwrap_or("");
    let token = p.get("slide_token").and_then(|v| v.as_str()).unwrap_or("");
    let offset = p.get("slide_offset").and_then(|v| v.as_i64()).unwrap_or(-1);
    verify_slide(&state, token, offset, p.get("slide_trace"), &ip)?;
    verify_turnstile(&state, p.get("turnstile_token").and_then(|v| v.as_str()).unwrap_or(""), &ip, &client_ua(&headers)).await?;
    issue_mail_code(&state, email, &ip, true).await?;
    Ok(Json(json!({ "ok": true, "message": "验证码已发送，5 分钟内有效" })))
}

#[worker::send]
pub async fn send_bind_email_code(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<Value>,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let ip = client_ip(&headers);
    let email = p.get("email").and_then(|v| v.as_str()).unwrap_or("");
    let token = p.get("slide_token").and_then(|v| v.as_str()).unwrap_or("");
    let offset = p.get("slide_offset").and_then(|v| v.as_i64()).unwrap_or(-1);
    verify_slide(&state, token, offset, p.get("slide_trace"), &ip)?;
    verify_turnstile(&state, p.get("turnstile_token").and_then(|v| v.as_str()).unwrap_or(""), &ip, &client_ua(&headers)).await?;
    issue_mail_code(&state, email, &ip, false).await?;
    Ok(Json(json!({ "ok": true })))
}

#[worker::send]
pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<Value>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    let username = p.get("username").and_then(|v| v.as_str()).unwrap_or("").trim();
    let password = p.get("password").and_then(|v| v.as_str()).unwrap_or("");
    let scope = format!("login:ip:{ip}:user:{username}");
    // 锁定前置：5 次临时锁 / 7 次硬锁后不再校验验证码、不再调用 /siteverify，直接拒绝
    check_lock(&state, &scope).await?;
    check_lock(&state, &account_scope(&username)).await?;
    verify_image_captcha(&state, p.get("captcha_id").and_then(|v| v.as_str()).unwrap_or(""), p.get("captcha_code").and_then(|v| v.as_str()).unwrap_or(""), &ip)?;
    verify_turnstile(&state, p.get("turnstile_token").and_then(|v| v.as_str()).unwrap_or(""), &ip, &client_ua(&headers)).await?;
    let row: Option<Value> = state.db.first("SELECT * FROM users WHERE username = ?1", &[text(username)]).await.map_err(werr)?;
    let ok = row.as_ref().and_then(|r| r.get("password_hash").and_then(|v| v.as_str()))
        .map(|h| verify_password(password, h)).unwrap_or(false);
    if !ok {
        record_failure(&state, &scope, Some(username)).await?;
        return Err(AppError::unauthorized("用户名或密码错误"));
    }
    clear_failures(&state, &scope).await?;
    clear_failures(&state, &account_scope(&username)).await?;
    let user = row.unwrap();
    let token = token_for(&user, &state);
    Ok(Json(json!({ "token": token, "user": auth_user(&user) })))
}

#[worker::send]
pub async fn login_by_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<Value>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    let email = p.get("email").and_then(|v| v.as_str()).unwrap_or("").trim().to_lowercase();
    let code = p.get("code").and_then(|v| v.as_str()).unwrap_or("").trim();
    let row: Option<Value> = state.db.first("SELECT * FROM users WHERE lower(email) = ?1", &[text(&email)]).await.map_err(werr)?;
    if let Some(u) = row.as_ref() {
        if let Some(username) = u.get("username").and_then(|v| v.as_str()) {
            check_lock(&state, &account_scope(username)).await?;
        }
    }
    let scope = format!("email-login:ip:{ip}");
    check_lock(&state, &scope).await?;
    verify_turnstile(&state, p.get("turnstile_token").and_then(|v| v.as_str()).unwrap_or(""), &ip, &client_ua(&headers)).await?;
    let saved = state.kv.get(&format!("mail:{email}")).text().await.map_err(|e| AppError::internal(e.to_string()))?;
    if saved.as_deref() != Some(code) || code.is_empty() {
        let account = row.as_ref().and_then(|u| u["username"].as_str());
        record_failure(&state, &scope, account).await?;
        return Err(AppError::bad("验证码不正确或已过期"));
    }
    let _ = state.kv.delete(&format!("mail:{email}")).await;
    clear_failures(&state, &scope).await?;
    // 注意：不清账号维度锁，密码错误导致的硬锁只能带外解除
    let user = row.ok_or_else(|| AppError::bad("该邮箱未绑定管理员账号"))?;
    let token = token_for(&user, &state);
    Ok(Json(json!({ "token": token, "user": auth_user(&user) })))
}

#[worker::send]
pub async fn me(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let claims = require_admin(&state, &headers).await?;
    let row: Option<Value> = state.db.first("SELECT * FROM users WHERE id = ?1", &[integer(claims.sub)]).await.map_err(werr)?;
    Ok(Json(auth_user(&row.ok_or_else(|| AppError::unauthorized("账号不存在"))?)))
}

#[worker::send]
pub async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<Value>,
) -> ApiResult<Json<Value>> {
    let claims = require_admin(&state, &headers).await?;
    let row: Option<Value> = state.db.first("SELECT * FROM users WHERE id = ?1", &[integer(claims.sub)]).await.map_err(werr)?;
    let user = row.ok_or_else(|| AppError::unauthorized("账号不存在"))?;
    let must = user.get("must_change_password").and_then(|v| v.as_i64()).unwrap_or(0) != 0;
    if !must {
        let old = p.get("old_password").and_then(|v| v.as_str()).unwrap_or("");
        let hash = user.get("password_hash").and_then(|v| v.as_str()).unwrap_or("");
        if !verify_password(old, hash) { return Err(AppError::bad("原密码不正确")); }
    }
    let new = p.get("new_password").and_then(|v| v.as_str()).unwrap_or("");
    if new.len() < 6 || new.len() > 128 { return Err(AppError::bad("新密码需为 6～128 个字符")); }
    let hash = hash_password(new)?;
    state.db.run("UPDATE users SET password_hash = ?1, must_change_password = 0 WHERE id = ?2", &[text(&hash), integer(claims.sub)]).await.map_err(werr)?;
    let updated: Value = state.db.first("SELECT * FROM users WHERE id = ?1", &[integer(claims.sub)]).await.map_err(werr)?.unwrap();
    Ok(Json(json!({ "ok": true, "token": token_for(&updated, &state), "user": auth_user(&updated) })))
}

#[worker::send]
pub async fn bind_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<Value>,
) -> ApiResult<Json<Value>> {
    let claims = require_admin(&state, &headers).await?;
    let email = p.get("email").and_then(|v| v.as_str()).unwrap_or("").trim().to_lowercase();
    let code = p.get("code").and_then(|v| v.as_str()).unwrap_or("").trim();
    let saved = state.kv.get(&format!("mail:{email}")).text().await.map_err(|e| AppError::internal(e.to_string()))?;
    if saved.as_deref() != Some(code) || code.is_empty() { return Err(AppError::bad("验证码不正确或已过期")); }
    let conflict: Option<Value> = state.db.first("SELECT id FROM users WHERE lower(email) = ?1 AND id != ?2", &[text(&email), integer(claims.sub)]).await.map_err(werr)?;
    if conflict.is_some() { return Err(AppError::conflict("该邮箱已被绑定")); }
    let _ = state.kv.delete(&format!("mail:{email}")).await;
    state.db.run("UPDATE users SET email = ?1 WHERE id = ?2", &[text(&email), integer(claims.sub)]).await.map_err(werr)?;
    let user: Value = state.db.first("SELECT * FROM users WHERE id = ?1", &[integer(claims.sub)]).await.map_err(werr)?.unwrap();
    Ok(Json(json!({ "ok": true, "token": token_for(&user, &state), "user": auth_user(&user) })))
}

#[worker::send]
pub async fn security_status(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({
        "image_captcha": true, "slide_captcha": true,
        "mail_enabled": state.mail_enabled(),
        "turnstile_enabled": !state.turnstile_secret.is_empty() && !state.turnstile_site_key.is_empty(),
        "turnstile_site_key": state.turnstile_site_key
    })))
}

#[worker::send]
pub async fn get_site_settings(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(settings_public(&state.db).await?))
}

#[worker::send]
pub async fn update_site_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<Value>,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    if let Some(obj) = p.as_object() {
        for (k, v) in obj {
            if !crate::public::PUBLIC_SETTING_KEYS.contains(&k.as_str()) || k.starts_with("r2_") {
                continue;
            }
            let val = match v {
                Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
                Value::Null => String::new(),
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            state.db.run(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
                &[text(k), text(&val)],
            ).await.map_err(werr)?;
        }
    }
    Ok(Json(settings_public(&state.db).await?))
}

// ---------- 文章 CRUD ----------

fn slugify(title: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let base = out.trim_matches('-').to_string();
    if base.is_empty() { format!("post-{}", Utc::now().timestamp()) } else { base }
}

fn str_field<'a>(p: &'a Value, k: &str) -> &'a str {
    p.get(k).and_then(|v| v.as_str()).unwrap_or("")
}

#[worker::send]
pub async fn admin_list_posts(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<Value>>> {
    let _ = require_admin(&state, &headers).await?;
    let mut items: Vec<Value> = state
        .db
        .all(&format!("{POST_SELECT} ORDER BY p.updated_at DESC, p.id DESC"), &[])
        .await
        .map_err(werr)?;
    fix_posts(&mut items);
    for item in &mut items {
        if let Some(obj) = item.as_object_mut() {
            obj.remove("content");
            obj.remove("category_id");
        }
    }
    Ok(Json(items))
}

/// 管理员确定所有改动完成后，手动一键把 D1 当前公开数据发布到 KV 快照。
/// 只有管理员 JWT + 可信客户端标识才能调用，公开面不存在任何发布入口。
#[worker::send]
pub async fn admin_publish_snapshot(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let info = publish_public_snapshot(&state).await?;
    Ok(Json(info))
}

#[worker::send]
pub async fn admin_snapshot_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    Ok(Json(published_snapshot_meta(&state).await?))
}

/// 管理端读取文章全文：允许草稿/已发布任意状态，且不增加阅读量。
/// 编辑页必须走此接口，不能用公开的 /api/posts/{slug}（公开接口拒草稿且会 +1 阅读量）。
#[worker::send]
pub async fn admin_get_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let mut post: Value = state
        .db
        .first(&format!("{POST_SELECT} WHERE p.id = ?1"), &[integer(id)])
        .await
        .map_err(werr)?
        .ok_or_else(|| AppError::not_found("文章不存在"))?;
    fix_post(&mut post);
    Ok(Json(post))
}

fn normalize_tags(p: &Value) -> String {
    let tags: Vec<String> = match p.get("tags") {
        Some(Value::Array(arr)) => arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_default(),
        _ => vec![],
    };
    serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into())
}

fn reading_time(content: &str) -> i64 {
    ((content.chars().count() + 399) / 400).max(1) as i64
}

#[worker::send]
pub async fn admin_create_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<Value>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = require_admin(&state, &headers).await?;
    let title = str_field(&p, "title").trim();
    if title.is_empty() { return Err(AppError::bad("请填写文章标题")); }
    let content = str_field(&p, "content");
    let mut slug = p.get("slug").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<String>())
        .unwrap_or_else(|| slugify(title));
    if slug.is_empty() { slug = slugify(title); }
    let exists: Option<Value> = state.db.first("SELECT id FROM posts WHERE slug = ?1", &[text(&slug)]).await.map_err(werr)?;
    if exists.is_some() { slug = format!("{slug}-{}", Utc::now().timestamp() % 100000); }
    let status = p.get("status").and_then(|v| v.as_str()).unwrap_or("draft");
    let published = if status == "published" { Some(now_rfc3339()) } else { None };
    let cat = p.get("category_id").and_then(|v| v.as_i64());
    let res = state.db.run(
        "INSERT INTO posts (title, slug, summary, content, cover_url, category_id, tags, status, pinned, featured, reading_time, published_at, created_at, updated_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        &[text(title), text(&slug), text(str_field(&p, "summary")), text(content), text(str_field(&p, "cover_url")),
          cat.map(integer).unwrap_or(D1Type::Null), text(&normalize_tags(&p)), text(status),
          integer(if p.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false) { 1 } else { 0 }),
          integer(if p.get("featured").and_then(|v| v.as_bool()).unwrap_or(false) { 1 } else { 0 }),
          integer(reading_time(content)),
          published.as_deref().map(text).unwrap_or(D1Type::Null), text(&now_rfc3339()), text(&now_rfc3339())],
    ).await.map_err(werr)?;
    let id = res.meta().map_err(werr)?.and_then(|m| m.last_row_id).unwrap_or(0);
    let mut post: Value = state.db.first(&format!("{POST_SELECT} WHERE p.id = ?1"), &[integer(id)]).await.map_err(werr)?.unwrap();
    fix_post(&mut post);
    Ok((StatusCode::CREATED, Json(post)))
}

#[worker::send]
pub async fn admin_update_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(p): Json<Value>,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let old: Option<Value> = state.db.first("SELECT * FROM posts WHERE id = ?1", &[integer(id)]).await.map_err(werr)?;
    let old = old.ok_or_else(|| AppError::not_found("文章不存在"))?;
    let get = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or_else(|| old.get(k).and_then(|v| v.as_str()).unwrap_or(""));
    let content = get("content");
    let status = get("status");
    let published = if status == "published" {
        old.get("published_at").and_then(|v| v.as_str()).map(str::to_string).unwrap_or_else(now_rfc3339)
    } else {
        String::new()
    };
    let cat = if p.as_object().map(|o| o.contains_key("category_id")).unwrap_or(false) {
        p.get("category_id").and_then(|v| v.as_i64()).map(integer).unwrap_or(D1Type::Null)
    } else {
        old.get("category_id").and_then(|v| v.as_i64()).map(integer).unwrap_or(D1Type::Null)
    };
    let pinned = if p.as_object().map(|o| o.contains_key("pinned")).unwrap_or(false) {
        if p.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false) { 1 } else { 0 }
    } else {
        old.get("pinned").and_then(|v| v.as_i64()).unwrap_or(0)
    };
    let featured = if p.as_object().map(|o| o.contains_key("featured")).unwrap_or(false) {
        if p.get("featured").and_then(|v| v.as_bool()).unwrap_or(false) { 1 } else { 0 }
    } else {
        old.get("featured").and_then(|v| v.as_i64()).unwrap_or(0)
    };
    let tags = if p.as_object().map(|o| o.contains_key("tags")).unwrap_or(false) { normalize_tags(&p) } else { old.get("tags").and_then(|v| v.as_str()).unwrap_or("[]").into() };
    state.db.run(
        "UPDATE posts SET title=?1, slug=?2, summary=?3, content=?4, cover_url=?5, category_id=?6, tags=?7, status=?8, pinned=?9, featured=?10, reading_time=?11, published_at=?12, updated_at=?13 WHERE id=?14",
        &[text(get("title")), text(get("slug")), text(get("summary")), text(content), text(get("cover_url")),
          cat, text(&tags), text(status), integer(pinned), integer(featured), integer(reading_time(content)),
          if published.is_empty() { D1Type::Null } else { text(&published) }, text(&now_rfc3339()), integer(id)],
    ).await.map_err(werr)?;
    let mut post: Value = state.db.first(&format!("{POST_SELECT} WHERE p.id = ?1"), &[integer(id)]).await.map_err(werr)?.unwrap();
    fix_post(&mut post);
    Ok(Json(post))
}

#[worker::send]
pub async fn admin_update_post_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(p): Json<Value>,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let status = str_field(&p, "status");
    if status != "published" && status != "draft" { return Err(AppError::bad("无效的文章状态")); }
    let published = if status == "published" { Some(now_rfc3339()) } else { None };
    state.db.run(
        "UPDATE posts SET status = ?1, published_at = COALESCE(published_at, ?2), updated_at = ?3 WHERE id = ?4",
        &[text(status), published.as_deref().map(text).unwrap_or(D1Type::Null), text(&now_rfc3339()), integer(id)],
    ).await.map_err(werr)?;
    let mut post: Value = state.db.first(&format!("{POST_SELECT} WHERE p.id = ?1"), &[integer(id)]).await.map_err(werr)?.ok_or_else(|| AppError::not_found("文章不存在"))?;
    fix_post(&mut post);
    Ok(Json(post))
}

#[worker::send]
pub async fn admin_delete_post(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let _ = require_admin(&state, &headers).await?;
    state.db.run("DELETE FROM posts WHERE id = ?1", &[integer(id)]).await.map_err(werr)?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- 分类 / 评论 / 项目 / 联系方式 / 模板 / 访问统计 ----------

#[worker::send]
pub async fn admin_create_category(State(state): State<AppState>, headers: HeaderMap, Json(p): Json<Value>) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = require_admin(&state, &headers).await?;
    let name = str_field(&p, "name").trim();
    let slug = str_field(&p, "slug").trim();
    if name.is_empty() || slug.is_empty() { return Err(AppError::bad("请填写分类名称与标识")); }
    let res = state.db.run(
        "INSERT INTO categories (name, slug, parent_id, hidden, sort_order, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
        &[text(name), text(slug), p.get("parent_id").and_then(|v| v.as_i64()).map(integer).unwrap_or(D1Type::Null),
          integer(if p.get("hidden").and_then(|v| v.as_bool()).unwrap_or(false) { 1 } else { 0 }),
          integer(p.get("sort_order").and_then(|v| v.as_i64()).unwrap_or(0)), text(&now_rfc3339())],
    ).await.map_err(werr)?;
    let id = res.meta().map_err(werr)?.and_then(|m| m.last_row_id).unwrap_or(0);
    let row: Value = state.db.first("SELECT * FROM categories WHERE id = ?1", &[integer(id)]).await.map_err(werr)?.unwrap();
    Ok((StatusCode::CREATED, Json(row)))
}

#[worker::send]
pub async fn admin_update_category(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(p): Json<Value>) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    state.db.run(
        "UPDATE categories SET name=?1, slug=?2, parent_id=?3, hidden=?4, sort_order=?5 WHERE id=?6",
        &[text(str_field(&p, "name")), text(str_field(&p, "slug")),
          p.get("parent_id").and_then(|v| v.as_i64()).map(integer).unwrap_or(D1Type::Null),
          integer(if p.get("hidden").and_then(|v| v.as_bool()).unwrap_or(false) { 1 } else { 0 }),
          integer(p.get("sort_order").and_then(|v| v.as_i64()).unwrap_or(0)), integer(id)],
    ).await.map_err(werr)?;
    Ok(Json(state.db.first("SELECT * FROM categories WHERE id = ?1", &[integer(id)]).await.map_err(werr)?.ok_or_else(|| AppError::not_found("分类不存在"))?))
}

#[worker::send]
pub async fn admin_delete_category(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let _ = require_admin(&state, &headers).await?;
    state.db.run("DELETE FROM categories WHERE id = ?1", &[integer(id)]).await.map_err(werr)?;
    Ok(StatusCode::NO_CONTENT)
}

#[worker::send]
pub async fn admin_reorder_categories(State(state): State<AppState>, headers: HeaderMap, Json(p): Json<Value>) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let items = p.get("items").or_else(|| p.get("orders")).and_then(|v| v.as_array());
    if let Some(arr) = items {
        for item in arr {
            if let (Some(id), Some(order)) = (item.get("id").and_then(|v| v.as_i64()), item.get("sort_order").and_then(|v| v.as_i64())) {
                state.db.run("UPDATE categories SET sort_order = ?1 WHERE id = ?2", &[integer(order), integer(id)]).await.map_err(werr)?;
            }
        }
    }
    Ok(Json(json!({ "ok": true })))
}

#[worker::send]
pub async fn admin_list_comments(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Vec<Value>>> {
    let _ = require_admin(&state, &headers).await?;
    Ok(Json(state.db.all(&format!("{COMMENT_SELECT} ORDER BY cm.created_at DESC, cm.id DESC"), &[]).await.map_err(werr)?))
}

#[worker::send]
pub async fn admin_update_comment_status(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(p): Json<Value>) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let status = str_field(&p, "status");
    state.db.run("UPDATE comments SET status = ?1 WHERE id = ?2", &[text(status), integer(id)]).await.map_err(werr)?;
    Ok(Json(state.db.first(&format!("{COMMENT_SELECT} WHERE cm.id = ?1"), &[integer(id)]).await.map_err(werr)?.ok_or_else(|| AppError::not_found("评论不存在"))?))
}

#[worker::send]
pub async fn admin_delete_comment(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let _ = require_admin(&state, &headers).await?;
    state.db.run("DELETE FROM comments WHERE id = ?1", &[integer(id)]).await.map_err(werr)?;
    Ok(StatusCode::NO_CONTENT)
}

#[worker::send]
pub async fn admin_create_project(State(state): State<AppState>, headers: HeaderMap, Json(p): Json<Value>) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = require_admin(&state, &headers).await?;
    let res = state.db.run(
        "INSERT INTO projects (icon_url, icon_text, title, description, link_text, link, sort_order, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        &[text(str_field(&p, "icon_url")), text(str_field(&p, "icon_text")), text(str_field(&p, "title")),
          text(str_field(&p, "description")), text(if str_field(&p, "link_text").is_empty() { "查看详情" } else { str_field(&p, "link_text") }),
          text(str_field(&p, "link")), integer(p.get("sort_order").and_then(|v| v.as_i64()).unwrap_or(0)), text(&now_rfc3339())],
    ).await.map_err(werr)?;
    let id = res.meta().map_err(werr)?.and_then(|m| m.last_row_id).unwrap_or(0);
    Ok((StatusCode::CREATED, Json(state.db.first("SELECT * FROM projects WHERE id = ?1", &[integer(id)]).await.map_err(werr)?.unwrap())))
}

#[worker::send]
pub async fn admin_update_project(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(p): Json<Value>) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    state.db.run(
        "UPDATE projects SET icon_url=?1, icon_text=?2, title=?3, description=?4, link_text=?5, link=?6, sort_order=?7 WHERE id=?8",
        &[text(str_field(&p, "icon_url")), text(str_field(&p, "icon_text")), text(str_field(&p, "title")),
          text(str_field(&p, "description")), text(str_field(&p, "link_text")), text(str_field(&p, "link")),
          integer(p.get("sort_order").and_then(|v| v.as_i64()).unwrap_or(0)), integer(id)],
    ).await.map_err(werr)?;
    Ok(Json(state.db.first("SELECT * FROM projects WHERE id = ?1", &[integer(id)]).await.map_err(werr)?.ok_or_else(|| AppError::not_found("项目不存在"))?))
}

#[worker::send]
pub async fn admin_delete_project(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let _ = require_admin(&state, &headers).await?;
    state.db.run("DELETE FROM projects WHERE id = ?1", &[integer(id)]).await.map_err(werr)?;
    Ok(StatusCode::NO_CONTENT)
}

/// 前端与数据库列名统一用 `type`；兼容旧客户端的 `kind`，缺省按 text
fn contact_kind(p: &Value) -> &str {
    p.get("type")
        .or_else(|| p.get("kind"))
        .and_then(|v| v.as_str())
        .unwrap_or("text")
}

fn validate_contact(kind: &str, label: &str, value: &str) -> ApiResult<()> {
    if !matches!(kind, "text" | "link" | "image") { return Err(AppError::bad("联系方式类型仅支持 text / link / image")); }
    if label.trim().is_empty() || value.trim().is_empty() { return Err(AppError::bad("请填写联系方式名称与内容")); }
    if kind == "link" && !(value.starts_with("https://") || value.starts_with("http://") || value.starts_with("mailto:")) {
        return Err(AppError::bad("链接需以 https://、http:// 或 mailto: 开头"));
    }
    // 云端 R2 返回站内相对路径（/cdn-cgi/image/.../api/media/file?name=...），与本地 /uploads/ 一并放行
    let is_site_path = value.starts_with('/') && !value.starts_with("//");
    if kind == "image" && !(is_site_path || value.starts_with("https://") || value.starts_with("http://")) {
        return Err(AppError::bad("图片请上传文件或填写 http(s) 图片地址"));
    }
    Ok(())
}

#[worker::send]
pub async fn admin_create_contact(State(state): State<AppState>, headers: HeaderMap, Json(p): Json<Value>) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = require_admin(&state, &headers).await?;
    let kind = contact_kind(&p);
    let label = str_field(&p, "label").trim();
    let value = str_field(&p, "value").trim();
    validate_contact(kind, label, value)?;
    let res = state.db.run("INSERT INTO contacts (label, value, type) VALUES (?1,?2,?3)", &[text(label), text(value), text(kind)]).await.map_err(werr)?;
    let id = res.meta().map_err(werr)?.and_then(|m| m.last_row_id).unwrap_or(0);
    Ok((StatusCode::CREATED, Json(state.db.first("SELECT id, label, value, type FROM contacts WHERE id = ?1", &[integer(id)]).await.map_err(werr)?.unwrap())))
}

#[worker::send]
pub async fn admin_update_contact(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(p): Json<Value>) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let kind = contact_kind(&p);
    let label = str_field(&p, "label").trim();
    let value = str_field(&p, "value").trim();
    validate_contact(kind, label, value)?;
    state.db.run("UPDATE contacts SET label=?1, value=?2, type=?3 WHERE id=?4", &[text(label), text(value), text(kind), integer(id)]).await.map_err(werr)?;
    Ok(Json(state.db.first("SELECT id, label, value, type FROM contacts WHERE id = ?1", &[integer(id)]).await.map_err(werr)?.ok_or_else(|| AppError::not_found("联系方式不存在"))?))
}

#[worker::send]
pub async fn admin_delete_contact(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let _ = require_admin(&state, &headers).await?;
    state.db.run("DELETE FROM contacts WHERE id = ?1", &[integer(id)]).await.map_err(werr)?;
    Ok(StatusCode::NO_CONTENT)
}

#[worker::send]
pub async fn admin_list_templates(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Vec<Value>>> {
    let _ = require_admin(&state, &headers).await?;
    Ok(Json(state.db.all("SELECT * FROM templates ORDER BY id DESC", &[]).await.map_err(werr)?))
}

#[worker::send]
pub async fn admin_create_template(State(state): State<AppState>, headers: HeaderMap, Json(p): Json<Value>) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = require_admin(&state, &headers).await?;
    let name = str_field(&p, "name").trim();
    if name.is_empty() { return Err(AppError::bad("请填写模板名称")); }
    let res = state.db.run(
        "INSERT INTO templates (name, description, title_template, content, category, tags, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        &[text(name), text(str_field(&p, "description")), text(str_field(&p, "title_template")), text(str_field(&p, "content")),
          text(str_field(&p, "category")), text(if str_field(&p, "tags").is_empty() { "[]" } else { str_field(&p, "tags") }),
          text(&now_rfc3339()), text(&now_rfc3339())],
    ).await.map_err(werr)?;
    let id = res.meta().map_err(werr)?.and_then(|m| m.last_row_id).unwrap_or(0);
    Ok((StatusCode::CREATED, Json(state.db.first("SELECT * FROM templates WHERE id = ?1", &[integer(id)]).await.map_err(werr)?.unwrap())))
}

#[worker::send]
pub async fn admin_update_template(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(p): Json<Value>) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    state.db.run(
        "UPDATE templates SET name=?1, description=?2, title_template=?3, content=?4, category=?5, tags=?6, updated_at=?7 WHERE id=?8",
        &[text(str_field(&p, "name")), text(str_field(&p, "description")), text(str_field(&p, "title_template")),
          text(str_field(&p, "content")), text(str_field(&p, "category")),
          text(if str_field(&p, "tags").is_empty() { "[]" } else { str_field(&p, "tags") }), text(&now_rfc3339()), integer(id)],
    ).await.map_err(werr)?;
    Ok(Json(state.db.first("SELECT * FROM templates WHERE id = ?1", &[integer(id)]).await.map_err(werr)?.ok_or_else(|| AppError::not_found("模板不存在"))?))
}

#[worker::send]
pub async fn admin_delete_template(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let _ = require_admin(&state, &headers).await?;
    state.db.run("DELETE FROM templates WHERE id = ?1", &[integer(id)]).await.map_err(werr)?;
    Ok(StatusCode::NO_CONTENT)
}

#[worker::send]
pub async fn admin_clear_visits(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    state.db.run("DELETE FROM visit_logs", &[]).await.map_err(werr)?;
    Ok(Json(json!({ "visitors": 0 })))
}

#[worker::send]
pub async fn admin_visits_trend(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let days = q.get("days").and_then(|v| v.parse::<i64>().ok()).unwrap_or(14).clamp(1, 90);
    let today = Utc::now().date_naive();
    let mut dates = Vec::with_capacity(days as usize);
    for i in (0..days).rev() {
        dates.push((today - chrono::Duration::days(i)).format("%Y-%m-%d").to_string());
    }
    let rows: Vec<Value> = state.db.all("SELECT day, COUNT(DISTINCT visitor_key) AS uv, COUNT(*) AS pv FROM visit_logs GROUP BY day ORDER BY day ASC", &[]).await.map_err(werr)?;
    let mut map: HashMap<String, (i64, i64)> = HashMap::new();
    for r in rows {
        if let Some(d) = r.get("day").and_then(|v| v.as_str()) {
            map.insert(d.into(), (r.get("uv").and_then(|v| v.as_i64()).unwrap_or(0), r.get("pv").and_then(|v| v.as_i64()).unwrap_or(0)));
        }
    }
    let grid: Vec<Value> = dates.iter().map(|d| {
        let (uv, pv) = map.get(d).copied().unwrap_or((0, 0));
        json!({ "date": d, "uv": uv, "pv": pv })
    }).collect();
    Ok(Json(json!({ "days": days, "grid": grid })))
}

#[worker::send]
pub async fn reset_demo(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    for table in ["comments", "post_reactions", "visit_logs"] {
        state.db.run(&format!("DELETE FROM {table}"), &[]).await.map_err(werr)?;
    }
    state.db.run("UPDATE posts SET view_count = 0, like_count = 0", &[]).await.map_err(werr)?;
    Ok(Json(json!({ "ok": true })))
}
