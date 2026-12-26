#![forbid(unsafe_code)]

mod auth;
mod db;
mod error;
mod handlers;
mod models;
mod security;
mod state;
mod r2_storage;

use crate::{
    handlers::*,
    security::api_guard::{api_guard, local_only_guard, CLIENT_HEADER},
    state::AppState,
};
use axum::{
    extract::State,
    http::{header, Method, StatusCode},
    response::Json,
    routing::{get, patch, post, put},
    Router,
};
use rand_core::{OsRng, RngCore};
use serde_json::json;
use std::{net::SocketAddr, path::PathBuf, sync::{Arc, Mutex}};
use tower_http::{
    cors::CorsLayer,
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};

fn load_jwt_secret(data_dir: &str) -> Result<String, Box<dyn std::error::Error>> {
    if let Ok(secret) = std::env::var("JWT_SECRET") {
        if !secret.is_empty() {
            return Ok(secret);
        }
    }
    std::fs::create_dir_all(data_dir)?;
    let path = PathBuf::from(data_dir).join(".jwt_secret");
    if let Ok(existing) = std::fs::read_to_string(&path) {
        if !existing.trim().is_empty() {
            return Ok(existing.trim().to_string());
        }
    }
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::write(&path, &secret)?;
    Ok(secret)
}

async fn health(State(_): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({ "status": "ok", "service": "msxt-backend", "version": env!("CARGO_PKG_VERSION") }))
}

async fn fallback() -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "error": "接口不存在" })),
    )
}

#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "msxt_backend=info,tower_http=info".into()),
        )
        .init();
    if PathBuf::from(".env").exists() {
        if let Err(e) = dotenvy::dotenv() {
            tracing::warn!("加载 .env 失败: {e}");
        }
    }

    let data_dir = std::env::var("DATA_DIR").unwrap_or_else(|_| "data".into());
    let db_path = format!("{data_dir}/blog.db");
    let jwt_secret = load_jwt_secret(&data_dir)?;
    let conn = db::init_db(&db_path).map_err(|e| format!("初始化数据库失败: {e}"))?;

    let security = security::Security::from_env_with_secret(&jwt_secret);
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        jwt_secret,
        security,
    };
    let bound_email_count: i64 = state
        .with_conn(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM users WHERE email IS NOT NULL AND email != ''",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap_or(0);
    tracing::info!(
        "安全配置: mail={}, admin_email_bound={}, turnstile={}",
        state.security.mailer.enabled(),
        bound_email_count > 0,
        !state.security.turnstile_secret.is_empty(),
    );

    let cors = CorsLayer::new()
        .allow_origin(tower_http::cors::AllowOrigin::list(
            state.security.origin_policy.cors_values(),
        ))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            header::HeaderName::from_static(CLIENT_HEADER),
        ])
        .expose_headers([header::RETRY_AFTER]);

    let api = Router::new()
        .route("/health", get(health))
        // 省请求：1 次拿齐公开基础数据 + 静态快照导出
        .route("/bootstrap", get(bootstrap::bootstrap))
        .route("/snapshot", get(bootstrap::snapshot))
        // Auth & settings
        .route("/auth/login", post(auth_settings::login))
        .route("/auth/me", get(auth_settings::me))
        .route("/auth/captcha", get(auth_security::image_captcha))
        .route("/auth/slide", get(auth_security::slide_challenge))
        .route("/auth/security/status", get(auth_security::security_status))
        .route("/auth/email/code", post(auth_security::send_email_code))
        .route("/auth/email/login", post(auth_security::login_by_email))
        .route("/admin/email/bind-code", post(auth_security::send_bind_email_code))
        .route("/admin/email/bind", post(auth_security::bind_email))
        .route("/admin/change-password", post(auth_settings::change_password))
        .route("/settings", get(auth_settings::get_site_settings).put(auth_settings::update_site_settings))
        // Public content
        .route("/posts", get(posts::list_posts))
        .route("/posts/{slug}", get(posts::get_post))
        .route("/posts/{slug}/like", post(posts::like_post))
        .route("/posts/{slug}/comments", get(comments::list_post_comments).post(comments::create_comment))
        .route("/posts/{slug}/reactions", get(reactions::get_reactions).post(reactions::post_reaction))
        .route("/comments/{id}/like", post(comments::like_comment))
        .route("/media/file", get(transfer::download_media))
        .route("/categories", get(taxonomy::list_categories))
        .route("/tags", get(taxonomy::list_tags))
        .route("/archive", get(taxonomy::get_archive))
        .route("/stats", get(taxonomy::get_stats))
        .route("/projects", get(projects::list_projects))
        .route("/contacts", get(contacts::list_contacts))
        .route("/track", post(contacts::record_visit))
        // Admin
        .route("/admin/visits", axum::routing::delete(contacts::admin_clear_visits))
        .route("/admin/visits/trend", get(contacts::admin_visits_trend))
        .route("/admin/contacts", post(contacts::admin_create_contact))
        .route("/admin/contacts/{id}", put(contacts::admin_update_contact).delete(contacts::admin_delete_contact))
        .route("/admin/projects", post(projects::admin_create_project))
        .route("/admin/projects/{id}", put(projects::admin_update_project).delete(projects::admin_delete_project))
        .route("/admin/posts", get(posts::admin_list_posts).post(posts::admin_create_post))
        .route("/admin/posts/{id}", get(posts::admin_get_post).put(posts::admin_update_post).delete(posts::admin_delete_post))
        .route("/admin/posts/{id}/status", axum::routing::patch(posts::admin_update_post_status))
        .route("/admin/categories", post(taxonomy::admin_create_category).put(taxonomy::admin_reorder_categories))
        .route("/admin/categories/{id}", put(taxonomy::admin_update_category).delete(taxonomy::admin_delete_category))
        .route("/admin/comments", get(comments::admin_list_comments))
        .route("/admin/comments/{id}", patch(comments::admin_update_comment_status).delete(comments::admin_delete_comment))
        .route("/admin/upload", post(auth_settings::upload_image))
        .route("/admin/upload/init", post(transfer::init_upload))
        .route("/admin/upload/status", get(transfer::upload_status))
        .route("/admin/upload/chunk", axum::routing::put(transfer::upload_chunk))
        .route("/admin/upload/complete", post(transfer::complete_upload))
        .route("/admin/upload/abort", axum::routing::delete(transfer::abort_upload))
        .route("/admin/media", get(media::list_media).delete(media::delete_media))
        .route("/admin/storage", get(storage::get_storage_config).put(storage::update_storage_config))
        .route("/admin/storage/test", post(storage::test_storage_config))
        .route("/admin/storage/status", get(storage::storage_status))
        .route("/admin/snapshot/status", get(bootstrap::snapshot_status))
        .route("/admin/snapshot/publish", post(bootstrap::publish_snapshot))
        .route("/admin/reset-demo", post(maintenance::reset_demo))
        .route("/admin/templates", get(templates::admin_list_templates).post(templates::admin_create_template))
        .route("/admin/templates/{id}", put(templates::admin_update_template).delete(templates::admin_delete_template))
        .fallback(fallback)
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            api_guard,
        ));

    std::fs::create_dir_all("uploads")?;
    let admin_entry = std::env::var("ADMIN_ENTRY")
        .or_else(|_| std::env::var("VITE_ADMIN_ENTRY"))
        .unwrap_or_else(|_| "/change-me-admin-entry".into());
    let admin_entry = if admin_entry.starts_with('/') {
        admin_entry
    } else {
        format!("/{admin_entry}")
    };
    let frontend_dist = PathBuf::from(
        std::env::var("FRONTEND_DIST").unwrap_or_else(|_| "../msxtfronted/dist".into()),
    );
    let mut app = Router::new()
        .nest("/api", api.clone())
        .nest(&format!("{admin_entry}/api"), api)
        .nest_service("/uploads", ServeDir::new("uploads"));

    if frontend_dist.join("index.html").exists() {
        let static_service = ServeDir::new(&frontend_dist)
            .fallback(ServeFile::new(frontend_dist.join("index.html")));
        app = app.fallback_service(static_service);
    } else {
        app = app.fallback(fallback);
    }

    let app = app
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state.clone());

    // 本地维护端口：只承载解锁等高危运维接口，公网 Router 完全不注册这些路径（访问直接 404）。
    let local_api = Router::new()
        .route("/admin/unlock", post(auth_settings::admin_unlock))
        .layer(axum::middleware::from_fn(local_only_guard))
        .fallback(fallback)
        .with_state(state.clone());
    let local_app = Router::new()
        .nest("/api", local_api)
        .with_state(state.clone());

    let addr = std::env::var("ADDR").unwrap_or_else(|_| "127.0.0.1:3001".into());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("码上星途后端已启动: http://{addr} (数据库: {db_path})");

    // 高熵后台入口需与前端 VITE_ADMIN_ENTRY 一致；启动时直接打印可点的后台地址
    let display_host = match addr.rsplit_once(':') {
        Some((host, port)) if matches!(host, "0.0.0.0" | "::" | "[::]" | "") => {
            format!("127.0.0.1:{port}")
        }
        _ => addr.clone(),
    };
    tracing::info!(
        "后台登录地址: http://{display_host}{admin_entry}/login （初始 admin / admin123，首登强制改密；入口请勿公开）"
    );

    let local_addr = std::env::var("LOCAL_ADMIN_ADDR").unwrap_or_else(|_| "127.0.0.1:3002".into());
    let local_socket: SocketAddr = local_addr.parse()?;
    if !local_socket.ip().is_loopback() {
        return Err("LOCAL_ADMIN_ADDR 只允许绑定回环地址（如 127.0.0.1:3002），禁止暴露到局域网或公网".into());
    }
    let local_listener = tokio::net::TcpListener::bind(local_socket).await?;
    tracing::info!("本地维护接口已启动（仅回环可访问）: http://{local_addr}/api/admin/unlock");

    tokio::try_join!(
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()),
        axum::serve(local_listener, local_app.into_make_service_with_connect_info::<SocketAddr>()),
    )?;
    Ok(())
}
