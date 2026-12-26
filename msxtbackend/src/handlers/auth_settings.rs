use crate::{
    auth::{create_token, hash_password, verify_password, AdminAuth},
    db::{get_settings, load_auth_user},
    error::{AppError, Result},
    handlers::media::{allowed_upload, is_image},
    models::{AuthUser, LoginRequest, SettingsPayload, SiteSettings},
    security::{
        api_guard::UNLOCK_HEADER, captcha, client_ip, login_lockout,
        login_lockout::LockState, turnstile,
    },
    state::AppState,
    r2_storage::{load_r2_config, put_object, storage_type},
};
use axum::{
    extract::{ConnectInfo, Multipart, State},
    http::HeaderMap,
    Json,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;
use std::{net::SocketAddr, path::PathBuf};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct ChangePasswordPayload {
    pub old_password: Option<String>,
    pub new_password: String,
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    connect: ConnectInfo<SocketAddr>,
    Json(payload): Json<LoginRequest>,
) -> Result<Json<serde_json::Value>> {
    let ip = client_ip(&headers, Some(connect));
    let security = &state.security;
    let limiter = &security.limiter;
    let ip_key = format!("login:ip:{ip}");
    let user_key = format!("login:user:{}", payload.username.trim().to_lowercase());
    // 锁定范围按 IP + 用户名隔离：他人刷错只会锁住他自己的来源，锁不到管理员
    let lock_key = login_lockout::scope(&ip, &payload.username);

    if let Err(secs) = limiter.check(&ip_key, 20, 900) {
        return Err(AppError::rate_limited(secs));
    }
    if let Err(secs) = limiter.check(&user_key, 10, 900) {
        return Err(AppError::rate_limited(secs));
    }
    match state.with_conn(|conn| login_lockout::check(conn, &lock_key))? {
        LockState::Ok => {}
        LockState::TempLocked(secs) => return Err(AppError::lockout_temp(secs)),
        LockState::HardLocked => return Err(AppError::lockout_hard()),
    }

    if !captcha::verify_image_captcha(
        &security.captcha_secret,
        &payload.captcha_id,
        &payload.captcha_code,
        &ip,
    ) {
        limiter.record_failure(&ip_key);
        return Err(AppError::BadRequest("图形验证码错误或已过期，请点击刷新".into()));
    }

    if !security.turnstile_secret.is_empty() {
        let ok = turnstile::verify(
            payload.turnstile_token.as_deref().unwrap_or(""),
            &security.turnstile_secret,
            Some(&ip),
        )
        .await
        .unwrap_or(false);
        if !ok {
            limiter.record_failure(&ip_key);
            return Err(AppError::BadRequest("人机验证失败，请重试".into()));
        }
    }

    let row = state.with_conn(|conn| {
        let res = conn.query_row(
            "SELECT id, password_hash FROM users WHERE username = ?1",
            params![payload.username.trim()],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        );
        match res {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    })?;

    let bad_password_error = |state: &AppState| -> Result<AppError> {
        let lock = state.with_conn(|conn| login_lockout::record_failure(conn, &lock_key))?;
        Ok(match lock {
            LockState::TempLocked(secs) => AppError::lockout_temp(secs),
            LockState::HardLocked => AppError::lockout_hard(),
            LockState::Ok => AppError::Unauthorized("用户名或密码错误".into()),
        })
    };

    let Some((id, password_hash)) = row else {
        return Err(bad_password_error(&state)?);
    };
    if !verify_password(&payload.password, &password_hash) {
        return Err(bad_password_error(&state)?);
    }

    limiter.record_success(&ip_key);
    limiter.record_success(&user_key);
    state.with_conn(|conn| login_lockout::record_success(conn, &lock_key))?;
    let user = state
        .with_conn(|conn| load_auth_user(conn, id))?
        .ok_or_else(|| AppError::Unauthorized("账号不存在".into()))?;
    let token = create_token(&user, &state.jwt_secret)?;
    Ok(Json(json!({ "token": token, "user": user })))
}

pub async fn me(AdminAuth(claims): AdminAuth, State(state): State<AppState>) -> Result<Json<AuthUser>> {
    let user = state
        .with_conn(|conn| load_auth_user(conn, claims.sub))?
        .ok_or_else(|| AppError::Unauthorized("账号不存在".into()))?;
    Ok(Json(user))
}

pub async fn change_password(
    AdminAuth(claims): AdminAuth,
    State(state): State<AppState>,
    Json(payload): Json<ChangePasswordPayload>,
) -> Result<Json<serde_json::Value>> {
    if payload.new_password.chars().count() < 6 {
        return Err(AppError::BadRequest("新密码至少需要 6 个字符".into()));
    }
    let hash = state.with_conn(|conn| {
        let (current, must_change): (String, bool) = conn.query_row(
            "SELECT password_hash, must_change_password FROM users WHERE id = ?1",
            params![claims.sub],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        // 首次登录强制改密时只需输入新密码与确认密码；之后修改密码仍需校验原密码
        if !must_change
            && !verify_password(payload.old_password.as_deref().unwrap_or(""), &current)
        {
            return Err(AppError::BadRequest("原密码不正确".into()));
        }
        if verify_password(&payload.new_password, &current) {
            return Err(AppError::BadRequest("新密码不能与原密码相同".into()));
        }
        Ok(hash_password(&payload.new_password)?)
    })?;
    state.with_conn(|conn| {
        conn.execute(
            "UPDATE users SET password_hash = ?1, must_change_password = 0 WHERE id = ?2",
            params![hash, claims.sub],
        )?;
        let user = load_auth_user(conn, claims.sub)?
            .ok_or_else(|| AppError::Unauthorized("账号不存在".into()))?;
        let token = create_token(&user, &state.jwt_secret)?;
        Ok(Json(json!({ "ok": true, "token": token, "user": user })))
    })
}

pub async fn get_site_settings(State(state): State<AppState>) -> Result<Json<SiteSettings>> {
    state.with_conn(|conn| Ok(Json(get_settings(conn)?)))
}

pub async fn update_site_settings(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Json(payload): Json<SettingsPayload>,
) -> Result<Json<SiteSettings>> {
    let updates: Vec<(&str, Option<String>)> = vec![
        ("site_title", payload.site_title.map(|v| v.trim().to_string())),
        ("site_subtitle", payload.site_subtitle.map(|v| v.trim().to_string())),
        ("author_name", payload.author_name.map(|v| v.trim().to_string())),
        ("author_bio", payload.author_bio.map(|v| v.trim().to_string())),
        ("author_avatar", payload.author_avatar.map(|v| v.trim().to_string())),
        ("author_banner", payload.author_banner.map(|v| v.trim().to_string())),
        ("github_url", payload.github_url.map(|v| v.trim().to_string())),
        ("email", payload.email.map(|v| v.trim().to_string())),
        ("icp", payload.icp.map(|v| v.trim().to_string())),
        ("comment_moderation", payload.comment_moderation.map(|v| v.to_string())),
        ("posts_per_page", payload.posts_per_page.map(|v| v.clamp(1, 50).to_string())),
        ("hero_greeting", payload.hero_greeting.map(|v| v.trim().to_string())),
        ("hero_name", payload.hero_name.map(|v| v.trim().to_string())),
        ("hero_wave", payload.hero_wave.map(|v| v.trim().to_string())),
        ("hero_title", payload.hero_title.map(|v| v.trim().to_string())),
        ("hero_subtitle", payload.hero_subtitle.map(|v| v.trim().to_string())),
        ("hero_tagline", payload.hero_tagline.map(|v| v.trim().to_string())),
        ("hero_badge_line1", payload.hero_badge_line1.map(|v| v.trim().to_string())),
        ("hero_badge_line2", payload.hero_badge_line2.map(|v| v.trim().to_string())),
        ("hero_badge_en", payload.hero_badge_en.map(|v| v.trim().to_string())),
        ("hero_badge_image", payload.hero_badge_image.map(|v| v.trim().to_string())),
        ("contact_url", payload.contact_url.map(|v| v.trim().to_string())),
        ("blog_url", payload.blog_url.map(|v| v.trim().to_string())),
        ("source_url", payload.source_url.map(|v| v.trim().to_string())),
    ];
    state.with_conn(|conn| {
        for (key, value) in updates {
            if let Some(value) = value {
                conn.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![key, value],
                )?;
            }
        }
        Ok(Json(get_settings(conn)?))
    })
}

pub async fn upload_image(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>> {
    let mode = state.with_conn(|conn| Ok(storage_type(conn)))?;
    let r2 = if mode == "r2" {
        Some(state.with_conn(load_r2_config)?)
    } else {
        None
    };
    let dir = PathBuf::from("uploads");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| AppError::Internal(format!("创建上传目录失败: {e}")))?;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("读取上传文件失败: {e}")))?
    {
        let mime = field.content_type().unwrap_or("").to_string();
        let original = field.file_name().unwrap_or("").to_string();
        let (ext, canonical_mime, max_bytes) = allowed_upload(&original, &mime)
            .ok_or_else(|| AppError::BadRequest("不支持的文件格式，请上传图片、音视频、PDF、ZIP、Office 或文本文件".into()))?;
        let data = field
            .bytes()
            .await
            .map_err(|e| AppError::BadRequest(format!("读取文件内容失败: {e}")))?;
        if data.is_empty() || data.len() as u64 > max_bytes {
            return Err(AppError::BadRequest(format!(
                "文件大小需在 1B～{}MB 之间",
                max_bytes / 1024 / 1024,
            )));
        }
        let filename = format!("{}.{}", Uuid::new_v4().simple(), ext);
        let kind = if is_image(&filename) { "image" } else { "file" };
        if let Some(cfg) = &r2 {
            if cfg.is_complete() {
                let key = format!("images/{}", filename);
                let url = put_object(cfg, &key, &data, canonical_mime).await?;
                return Ok(Json(json!({ "url": url, "storage": "r2", "kind": kind })));
            }
        }
        let path = dir.join(&filename);
        tokio::fs::write(&path, &data)
            .await
            .map_err(|e| AppError::Internal(format!("写入文件失败: {e}")))?;
        return Ok(Json(json!({ "url": format!("/uploads/{filename}"), "storage": "local", "kind": kind })));
    }
    Err(AppError::BadRequest("未找到上传文件，请使用 file 字段".into()))
}

/// 管理员解锁：仅绑定在回环地址的本地维护端口上，公网路由不注册此接口。
/// 双重校验：TCP 对端必须是回环 IP（不信任代理头）+ ADMIN_UNLOCK_TOKEN 常量时间比对。
/// Cloudflare 上不提供任何解锁 HTTP 接口，改用 `wrangler d1 execute` 带外清除 login_lockouts。
pub async fn admin_unlock(
    State(state): State<AppState>,
    headers: HeaderMap,
    connect: ConnectInfo<SocketAddr>,
) -> Result<Json<serde_json::Value>> {
    if !connect.0.ip().is_loopback() {
        return Err(AppError::Forbidden("维护接口仅允许本机回环调用".into()));
    }
    let ip = client_ip(&headers, Some(connect));
    if let Err(secs) = state
        .security
        .limiter
        .check(&format!("unlock:ip:{ip}"), 10, 3600)
    {
        return Err(AppError::rate_limited(secs));
    }
    let expected = std::env::var("ADMIN_UNLOCK_TOKEN").unwrap_or_default();
    let provided = headers
        .get(UNLOCK_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if expected.is_empty() || !login_lockout::constant_time_eq(provided, &expected) {
        return Err(AppError::Unauthorized(
            "解锁令牌无效，或服务端未配置 ADMIN_UNLOCK_TOKEN".into(),
        ));
    }
    let cleared = state.with_conn(|conn| login_lockout::unlock_all(conn))?;
    state.security.limiter.reset_login_failures();
    tracing::warn!("管理员已清除登录锁定: ip={ip}, cleared={cleared}");
    Ok(Json(json!({ "ok": true, "cleared": cleared })))
}
