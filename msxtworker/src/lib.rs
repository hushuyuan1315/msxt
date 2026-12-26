#![forbid(unsafe_code)]

mod admin;
mod d1;
mod public;
mod quota;
mod security;
mod transfer;
mod waf;

use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use security::{AppError, AppState};
use serde_json::json;
use tower_service::Service;
use worker::{event, Context, Env, HttpRequest, Result as WorkerResult};

fn router(state: AppState) -> Router {
    let admin_prefix = format!("{}/api", state.admin_entry);

    // 公开面：博客浏览、评论、点赞、媒体读取，任何人可访问
    let public_api = Router::new()
        .route("/health", get(|| async { Json(json!({ "status": "ok", "version": "1.0.0-worker" })) }))
        // 公开合并数据与静态快照源
        .route("/bootstrap", get(public::bootstrap))
        .route("/snapshot", get(public::snapshot))
        .route("/snapshot-live", get(public::snapshot_live))
        // 公开内容
        .route("/posts", get(public::list_posts))
        .route("/posts/{slug}", get(public::get_post))
        .route("/posts/{slug}/like", post(public::like_post))
        .route("/posts/{slug}/comments", get(public::list_post_comments).post(public::create_comment))
        .route("/posts/{slug}/reactions", get(public::get_reactions).post(public::post_reaction))
        .route("/comments/{id}/like", post(public::like_comment))
        .route("/media/file", get(transfer::download_media))
        .route("/categories", get(public::list_categories))
        .route("/tags", get(public::list_tags))
        .route("/archive", get(public::get_archive))
        .route("/stats", get(public::get_stats))
        .route("/projects", get(public::list_projects))
        .route("/contacts", get(public::list_contacts))
        .route("/track", post(public::record_visit));

    // 管理面：只挂载在高熵入口下，公开域名不留任何可猜测的认证/管理 API
    let admin_api = Router::new()
        // 认证与安全
        .route("/auth/login", post(admin::login))
        .route("/auth/me", get(admin::me))
        .route("/auth/captcha", get(admin::image_captcha))
        .route("/auth/slide", get(admin::slide_challenge))
        .route("/auth/security/status", get(admin::security_status))
        .route("/auth/email/code", post(admin::send_email_code))
        .route("/auth/email/login", post(admin::login_by_email))
        .route("/admin/email/bind-code", post(admin::send_bind_email_code))
        .route("/admin/email/bind", post(admin::bind_email))
        .route("/admin/change-password", post(admin::change_password))
        .route("/settings", get(admin::get_site_settings).put(admin::update_site_settings))
        // 管理端
        .route("/admin/visits", delete(admin::admin_clear_visits))
        .route("/admin/visits/trend", get(admin::admin_visits_trend))
        .route("/admin/contacts", post(admin::admin_create_contact))
        .route("/admin/contacts/{id}", put(admin::admin_update_contact).delete(admin::admin_delete_contact))
        .route("/admin/projects", post(admin::admin_create_project))
        .route("/admin/projects/{id}", put(admin::admin_update_project).delete(admin::admin_delete_project))
        .route("/admin/posts", get(admin::admin_list_posts).post(admin::admin_create_post))
        .route("/admin/posts/{id}", get(admin::admin_get_post).put(admin::admin_update_post).delete(admin::admin_delete_post))
        .route("/admin/snapshot/status", get(admin::admin_snapshot_status))
        .route("/admin/snapshot/publish", post(admin::admin_publish_snapshot))
        .route("/admin/posts/{id}/status", patch(admin::admin_update_post_status))
        .route("/admin/categories", post(admin::admin_create_category).put(admin::admin_reorder_categories))
        .route("/admin/categories/{id}", put(admin::admin_update_category).delete(admin::admin_delete_category))
        .route("/admin/comments", get(admin::admin_list_comments))
        .route("/admin/comments/{id}", patch(admin::admin_update_comment_status).delete(admin::admin_delete_comment))
        .route("/admin/upload", post(transfer::upload_image))
        .route("/admin/upload/init", post(transfer::upload_init))
        .route("/admin/upload/status", get(transfer::upload_status))
        .route("/admin/upload/chunk", put(transfer::upload_chunk))
        .route("/admin/upload/complete", post(transfer::upload_complete))
        .route("/admin/upload/abort", delete(transfer::upload_abort))
        .route("/admin/media", get(transfer::list_media).delete(transfer::delete_media))
        .route("/admin/storage", get(transfer::get_storage).put(transfer::update_storage))
        .route("/admin/storage/test", post(transfer::test_storage))
        .route("/admin/storage/status", get(transfer::storage_status))
        .route("/admin/quota", get(transfer::admin_quota))
        .route("/admin/reset-demo", post(admin::reset_demo))
        .route("/admin/templates", get(admin::admin_list_templates).post(admin::admin_create_template))
        .route("/admin/templates/{id}", put(admin::admin_update_template).delete(admin::admin_delete_template));

    Router::new()
        .nest("/api", public_api)
        .nest(&admin_prefix, admin_api)
        .with_state(state)
}

/// 旧管理路径一律伪装成 404，不返回 403、不触发 D1/KV/Turnstile/告警，
/// 让扫描器无法区分「接口不存在」与「接口被保护」。
fn is_legacy_admin_path(path: &str) -> bool {
    path.starts_with("/api/auth/")
        || path.starts_with("/api/admin/")
        || path == "/api/auth"
        || path == "/api/admin"
        || path == "/api/settings"
}

#[event(fetch)]
async fn fetch(
    req: HttpRequest,
    env: Env,
    _ctx: Context,
) -> WorkerResult<axum::http::Response<axum::body::Body>> {
    let state = match AppState::from_env(&env) {
        Ok(state) => state,
        Err(err) => return Ok(app_error_response(err)),
    };
    let path = req.uri().path();

    // 第一道边缘门禁：公开域名上的旧后台接口直接 404（已调用 Worker）
    if is_legacy_admin_path(path) {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }

    // 扫描器特征路径在边缘直接 403（会消耗 Worker 和 D1 额度），并可按小时发邮件告警
    if let Err(err) = waf::check_probe(&state, path, &security::client_ip(req.headers())).await {
        return Ok(app_error_response(err));
    }
    if let Err(err) = state.check_origin(req.headers(), req.method()) {
        return Ok(app_error_response(err));
    }
    // 管理写接口要求可信客户端标识（与本地 api_guard 一致）
    let admin_api_prefix = format!("{}/api", state.admin_entry);
    let admin_write = (path.starts_with(&format!("{admin_api_prefix}/admin/"))
        || path == format!("{admin_api_prefix}/settings"))
        && !matches!(req.method(), &axum::http::Method::GET | &axum::http::Method::HEAD | &axum::http::Method::OPTIONS);
    if admin_write {
        let has_client = req.headers().get("x-msxt-client").and_then(|v| v.to_str().ok()) == Some("web");
        if !has_client {
            return Ok(app_error_response(AppError::forbidden("缺少可信客户端标识")));
        }
    }
    Ok(router(state).call(req).await?)
}

fn app_error_response(err: AppError) -> axum::http::Response<axum::body::Body> {
    err.into_response()
}
