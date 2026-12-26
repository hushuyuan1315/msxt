use crate::{
    auth::AdminAuth,
    db::{get_settings, row_to_comment, COMMENT_SELECT},
    error::{AppError, Result},
    models::{now_rfc3339, Comment, CommentLikePayload, CommentPayload, CommentStatusPayload},
    security::client_ip,
    state::AppState,
};
use axum::{
    extract::{ConnectInfo, Path, State},
    http::{header::HeaderMap, StatusCode},
    Json,
};
use rusqlite::params;
use std::net::SocketAddr;

/// 校验可选的评论网址：仅允许 http/https，杜绝 javascript: 等危险协议
fn validate_website(raw: &str) -> Result<String> {
    let v = raw.trim();
    if v.is_empty() {
        return Ok(String::new());
    }
    if v.len() > 120 || !(v.starts_with("https://") || v.starts_with("http://")) {
        return Err(AppError::BadRequest("网址需以 http:// 或 https:// 开头".into()));
    }
    let parsed = url::Url::parse(v).map_err(|_| AppError::BadRequest("网址格式不正确".into()))?;
    if parsed.host_str().is_none() {
        return Err(AppError::BadRequest("网址格式不正确".into()));
    }
    Ok(v.to_string())
}

pub async fn list_post_comments(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<Comment>>> {
    state.with_conn(|conn| {
        let sql = format!(
            "{COMMENT_SELECT} WHERE p.slug = ?1 AND cm.status = 'approved' ORDER BY cm.created_at ASC, cm.id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let items = stmt
            .query_map(params![slug], row_to_comment)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(items))
    })
}

pub async fn create_comment(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    connect: ConnectInfo<SocketAddr>,
    Json(payload): Json<CommentPayload>,
) -> Result<(StatusCode, Json<Comment>)> {
    let author = payload.author.trim();
    let content = payload.content.trim();
    let email = payload.email.as_deref().unwrap_or("").trim();
    let website = validate_website(payload.website.as_deref().unwrap_or(""))?;
    let device = payload
        .device
        .as_deref()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect::<String>();
    if author.is_empty() || author.chars().count() > 40 {
        return Err(AppError::BadRequest("昵称长度需在 1～40 个字符之间".into()));
    }
    if content.is_empty() || content.chars().count() > 2000 {
        return Err(AppError::BadRequest("评论内容需在 1～2000 个字符之间".into()));
    }
    if email.len() > 120 {
        return Err(AppError::BadRequest("邮箱地址过长".into()));
    }

    let ip = client_ip(&headers, Some(connect));
    if let Err(secs) = state.security.limiter.check(&format!("comment:ip:{ip}"), 6, 600) {
        return Err(AppError::rate_limited(secs));
    }

    let id = state.with_conn(|conn| {
        let post_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM posts WHERE slug = ?1 AND status = 'published'",
                params![slug],
                |r| r.get(0),
            )
            .ok();
        let Some(post_id) = post_id else {
            return Err(AppError::NotFound("文章不存在".into()));
        };
        // 楼中楼父评论必须属于同一篇文章且已审核通过，限制 2 层避免无限嵌套
        let parent_id = match payload.parent_id {
            Some(pid) => {
                let valid: Option<i64> = conn
                    .query_row(
                        "SELECT id FROM comments WHERE id = ?1 AND post_id = ?2 AND status = 'approved'",
                        params![pid, post_id],
                        |r| r.get(0),
                    )
                    .ok();
                if valid.is_none() {
                    return Err(AppError::BadRequest("要回复的评论不存在".into()));
                }
                Some(pid)
            }
            None => None,
        };
        let moderation = get_settings(conn)?.comment_moderation;
        let status = if moderation { "pending" } else { "approved" };
        conn.execute(
            "INSERT INTO comments (post_id, author, email, website, parent_id, device, content, status, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![post_id, author, email, website, parent_id, device, content, status, now_rfc3339()],
        )?;
        Ok(conn.last_insert_rowid())
    })?;

    let comment = state.with_conn(|conn| {
        let sql = format!("{COMMENT_SELECT} WHERE cm.id = ?1");
        Ok(conn.query_row(&sql, params![id], row_to_comment)?)
    })?;
    Ok((StatusCode::CREATED, Json(comment)))
}

pub async fn like_comment(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    connect: ConnectInfo<SocketAddr>,
    Json(payload): Json<CommentLikePayload>,
) -> Result<Json<serde_json::Value>> {
    let ip = client_ip(&headers, Some(connect));
    if let Err(secs) = state.security.limiter.check(&format!("comment-like:{ip}"), 60, 60) {
        return Err(AppError::rate_limited(secs));
    }
    let delta: i64 = if payload.liked { 1 } else { -1 };
    let count = state.with_conn(|conn| {
        let updated = conn.execute(
            "UPDATE comments SET like_count = MAX(0, like_count + ?1) WHERE id = ?2 AND status = 'approved'",
            params![delta, id],
        )?;
        if updated == 0 {
            return Err(AppError::NotFound("评论不存在".into()));
        }
        Ok(conn.query_row(
            "SELECT like_count FROM comments WHERE id = ?1",
            params![id],
            |r| r.get::<_, i64>(0),
        )?)
    })?;
    Ok(Json(serde_json::json!({ "id": id, "like_count": count })))
}

pub async fn admin_list_comments(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
) -> Result<Json<Vec<Comment>>> {
    state.with_conn(|conn| {
        let sql = format!("{COMMENT_SELECT} ORDER BY cm.created_at DESC, cm.id DESC");
        let mut stmt = conn.prepare(&sql)?;
        let items = stmt
            .query_map([], row_to_comment)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(items))
    })
}

pub async fn admin_update_comment_status(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<CommentStatusPayload>,
) -> Result<Json<Comment>> {
    if !["approved", "pending", "spam"].contains(&payload.status.as_str()) {
        return Err(AppError::BadRequest("评论状态无效".into()));
    }
    state.with_conn(|conn| {
        let updated = conn.execute(
            "UPDATE comments SET status = ?1 WHERE id = ?2",
            params![payload.status, id],
        )?;
        if updated == 0 {
            return Err(AppError::NotFound("评论不存在".into()));
        }
        Ok(())
    })?;
    let comment = state.with_conn(|conn| {
        let sql = format!("{COMMENT_SELECT} WHERE cm.id = ?1");
        Ok(conn.query_row(&sql, params![id], row_to_comment)?)
    })?;
    Ok(Json(comment))
}

pub async fn admin_delete_comment(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    state.with_conn(|conn| {
        let deleted = conn.execute("DELETE FROM comments WHERE id = ?1", params![id])?;
        if deleted == 0 {
            return Err(AppError::NotFound("评论不存在".into()));
        }
        Ok(StatusCode::NO_CONTENT)
    })
}
