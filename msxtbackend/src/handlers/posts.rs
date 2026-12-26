use crate::{
    auth::AdminAuth,
    db::{get_settings, row_to_post, row_to_post_summary, unique_post_slug, POST_SELECT},
    error::{AppError, Result},
    models::{
        estimate_reading_time, extract_summary, now_rfc3339, slugify, Paged, Post, PostPayload,
        PostSummary,
    },
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use rusqlite::{params, params_from_iter, ToSql};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct PostQuery {
    pub page: Option<i64>,
    pub page_size: Option<i64>,
    pub category: Option<String>,
    pub tag: Option<String>,
    pub q: Option<String>,
    pub sort: Option<String>,
}

/// 排序白名单：外部 sort 参数只能映射到以下静态 SQL 片段，绝不进入 SQL 文本
/// 真置顶始终最前，其次精选，再按所选排序字段
const PINNED_FIRST: &str = "p.pinned DESC, p.featured DESC, ";
const ORDER_DEFAULT: &str = "p.published_at DESC, p.id DESC";
const ORDER_POPULAR: &str = "p.view_count DESC, p.published_at DESC";
const ORDER_LIKES: &str = "p.like_count DESC, p.published_at DESC";
const ORDER_OLDEST: &str = "p.published_at ASC";

/// 转义 LIKE 通配符（先转义反斜杠本身，再转义 % 与 _，避免 \% 绕过 ESCAPE）
fn escape_like(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// 构造文章列表的参数化预编译语句。
/// 安全不变式：返回的 SQL 文本只由常量与白名单片段组成，外部输入全部进入 binds。
pub(crate) fn build_post_query(
    query: &PostQuery,
) -> (String, String, Vec<String>) {
    let mut where_parts = vec!["p.status = 'published'".to_string()];
    let mut binds: Vec<String> = Vec::new();

    if let Some(category) = query.category.as_deref().filter(|s| !s.is_empty()) {
        where_parts.push("(c.slug = ? OR c.name = ?)".into());
        binds.push(category.to_string());
        binds.push(category.to_string());
    }
    if let Some(tag) = query.tag.as_deref().filter(|s| !s.is_empty()) {
        where_parts.push("EXISTS (SELECT 1 FROM json_each(p.tags) WHERE value = ?)".into());
        binds.push(tag.to_string());
    }
    if let Some(q) = query.q.as_deref().filter(|s| !s.trim().is_empty()) {
        let like = format!("%{}%", escape_like(q.trim()));
        where_parts.push("(p.title LIKE ? ESCAPE '\\' OR p.summary LIKE ? ESCAPE '\\' OR p.content LIKE ? ESCAPE '\\' OR p.tags LIKE ? ESCAPE '\\')".into());
        for _ in 0..4 {
            binds.push(like.clone());
        }
    }

    let where_sql = where_parts.join(" AND ");
    let order_sql = match query.sort.as_deref() {
        Some("popular") => format!("{PINNED_FIRST}{ORDER_POPULAR}"),
        Some("likes") => format!("{PINNED_FIRST}{ORDER_LIKES}"),
        Some("oldest") => format!("{PINNED_FIRST}{ORDER_OLDEST}"),
        _ => format!("{PINNED_FIRST}{ORDER_DEFAULT}"),
    };

    let count_sql = format!(
        "SELECT COUNT(*) FROM posts p LEFT JOIN categories c ON c.id = p.category_id WHERE {where_sql}"
    );
    let sql = format!("{POST_SELECT} WHERE {where_sql} ORDER BY {order_sql} LIMIT ? OFFSET ?");
    (count_sql, sql, binds)
}

pub async fn list_posts(
    State(state): State<AppState>,
    Query(query): Query<PostQuery>,
) -> Result<Json<Paged<PostSummary>>> {
    state.with_conn(|conn| {
        let default_size = get_settings(conn)?.posts_per_page;
        let page = query.page.unwrap_or(1).max(1);
        let page_size = query.page_size.unwrap_or(default_size).clamp(1, 100);
        let offset = (page - 1) * page_size;

        let (count_sql, sql, binds) = build_post_query(&query);
        let refs: Vec<&dyn ToSql> = binds.iter().map(|b| b as &dyn ToSql).collect();
        let total: i64 = conn.query_row(&count_sql, params_from_iter(refs.iter().copied()), |r| r.get(0))?;

        let mut refs: Vec<&dyn ToSql> = binds.iter().map(|b| b as &dyn ToSql).collect();
        refs.push(&page_size);
        refs.push(&offset);
        let mut stmt = conn.prepare(&sql)?;
        let items = stmt
            .query_map(params_from_iter(refs), row_to_post_summary)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(Json(Paged {
            total_pages: (total + page_size - 1) / page_size,
            items,
            total,
            page,
            page_size,
        }))
    })
}

pub async fn get_post(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Json<Post>> {
    state.with_conn(|conn| {
        let sql = format!("{POST_SELECT} WHERE p.slug = ?1 AND p.status = 'published'");
        let post: Post = conn.query_row(&sql, params![slug], row_to_post)?;
        conn.execute(
            "UPDATE posts SET view_count = view_count + 1 WHERE id = ?1",
            params![post.id],
        )?;
        let mut updated = post;
        updated.view_count += 1;
        Ok(Json(updated))
    })
}

/// 点赞/取消点赞（客户端本地保存状态，单次 POST 切换，无额外查询）。
/// body: { "liked": true | false }；缺省为 true，兼容旧调用。
pub async fn like_post(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    body: Option<Json<serde_json::Value>>,
) -> Result<Json<serde_json::Value>> {
    let liked = body
        .and_then(|Json(v)| v.get("liked").and_then(|x| x.as_bool()))
        .unwrap_or(true);
    state.with_conn(|conn| {
        let updated = if liked {
            conn.execute(
                "UPDATE posts SET like_count = like_count + 1 WHERE slug = ?1 AND status = 'published'",
                params![slug],
            )?
        } else {
            // 防止重复取消导致计数为负
            conn.execute(
                "UPDATE posts SET like_count = MAX(0, like_count - 1) WHERE slug = ?1 AND status = 'published'",
                params![slug],
            )?
        };
        if updated == 0 {
            return Err(AppError::NotFound("文章不存在".into()));
        }
        let likes: i64 = conn.query_row(
            "SELECT like_count FROM posts WHERE slug = ?1",
            params![slug],
            |r| r.get(0),
        )?;
        Ok(Json(serde_json::json!({ "like_count": likes, "liked": liked })))
    })
}

pub async fn admin_list_posts(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
) -> Result<Json<Vec<PostSummary>>> {
    state.with_conn(|conn| {
        let sql = format!("{POST_SELECT} ORDER BY p.updated_at DESC, p.id DESC");
        let mut stmt = conn.prepare(&sql)?;
        let items = stmt
            .query_map([], row_to_post_summary)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(items))
    })
}

fn normalize_payload(payload: &PostPayload) -> Result<(String, String, String, Vec<String>, String, bool, bool)> {
    let title = payload.title.trim();
    if title.is_empty() {
        return Err(AppError::BadRequest("文章标题不能为空".into()));
    }
    if payload.content.trim().is_empty() {
        return Err(AppError::BadRequest("文章内容不能为空".into()));
    }
    let slug = payload
        .slug
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(slugify)
        .unwrap_or_else(|| slugify(title));
    let summary = payload
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| extract_summary(&payload.content, 130));
    let tags: Vec<String> = payload
        .tags
        .clone()
        .unwrap_or_default()
        .into_iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let status = payload.status.as_deref().unwrap_or("draft");
    if status != "published" && status != "draft" {
        return Err(AppError::BadRequest("状态只能是 published 或 draft".into()));
    }
    Ok((
        title.to_string(),
        slug,
        summary,
        tags,
        status.to_string(),
        payload.pinned.unwrap_or(false),
        payload.featured.unwrap_or(false),
    ))
}

pub async fn admin_create_post(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Json(payload): Json<PostPayload>,
) -> Result<(StatusCode, Json<Post>)> {
    let (title, desired_slug, summary, tags, status, pinned, featured) = normalize_payload(&payload)?;
    let cover_url = payload.cover_url.as_deref().unwrap_or("").trim().to_string();
    let reading_time = estimate_reading_time(&payload.content);
    let now = now_rfc3339();
    let published_at: Option<String> = if status == "published" {
        Some(payload.published_at.clone().unwrap_or_else(|| now.clone()))
    } else {
        None
    };

    let id = state.with_conn(|conn| {
        let slug = unique_post_slug(conn, &desired_slug, None)?;
        let tags_json = serde_json::to_string(&tags)?;
        conn.execute(
            r#"INSERT INTO posts
               (title, slug, summary, content, cover_url, category_id, tags, status, pinned, featured,
                reading_time, published_at, created_at, updated_at)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)"#,
            params![
                title,
                slug,
                summary,
                payload.content,
                cover_url,
                payload.category_id,
                tags_json,
                status,
                pinned as i64,
                featured as i64,
                reading_time,
                published_at,
                now,
                now
            ],
        )?;
        Ok(conn.last_insert_rowid())
    })?;

    let post = state.with_conn(|conn| {
        let sql = format!("{POST_SELECT} WHERE p.id = ?1");
        Ok(conn.query_row(&sql, params![id], row_to_post)?)
    })?;
    Ok((StatusCode::CREATED, Json(post)))
}

pub async fn admin_update_post(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<PostPayload>,
) -> Result<Json<Post>> {
    let (title, desired_slug, summary, tags, status, pinned, featured) = normalize_payload(&payload)?;
    let cover_url = payload.cover_url.as_deref().unwrap_or("").trim().to_string();
    let reading_time = estimate_reading_time(&payload.content);
    let now = now_rfc3339();

    state.with_conn(|conn| {
        let exists: i64 = conn.query_row(
            "SELECT COUNT(*) FROM posts WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        if exists == 0 {
            return Err(AppError::NotFound("文章不存在".into()));
        }
        let slug = unique_post_slug(conn, &desired_slug, Some(id))?;
        let published_at: Option<String> = conn.query_row(
            "SELECT published_at FROM posts WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        let published_at: Option<String> = if status == "published" {
            Some(
                payload
                    .published_at
                    .clone()
                    .or(published_at)
                    .unwrap_or_else(|| now.clone()),
            )
        } else {
            None
        };
        let tags_json = serde_json::to_string(&tags)?;
        conn.execute(
            r#"UPDATE posts SET
                title = ?1, slug = ?2, summary = ?3, content = ?4, cover_url = ?5,
                category_id = ?6, tags = ?7, status = ?8, pinned = ?9, featured = ?10,
                reading_time = ?11, published_at = ?12, updated_at = ?13
               WHERE id = ?14"#,
            params![
                title, slug, summary, payload.content, cover_url, payload.category_id,
                tags_json, status, pinned as i64, featured as i64, reading_time, published_at, now, id
            ],
        )?;
        Ok(())
    })?;

    let post = state.with_conn(|conn| {
        let sql = format!("{POST_SELECT} WHERE p.id = ?1");
        Ok(conn.query_row(&sql, params![id], row_to_post)?)
    })?;
    Ok(Json(post))
}

#[derive(Debug, Deserialize)]
pub struct PostStatusPayload {
    pub status: String,
}

pub async fn admin_update_post_status(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<PostStatusPayload>,
) -> Result<Json<PostSummary>> {
    if payload.status != "published" && payload.status != "draft" {
        return Err(AppError::BadRequest("状态只能是 published 或 draft".into()));
    }
    state.with_conn(|conn| {
        let now = now_rfc3339();
        let published_at = if payload.status == "published" {
            let existing: Option<String> = conn.query_row(
                "SELECT published_at FROM posts WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )?;
            Some(existing.unwrap_or_else(|| now.clone()))
        } else {
            None
        };
        let updated = conn.execute(
            "UPDATE posts SET status = ?1, published_at = ?2, updated_at = ?3 WHERE id = ?4",
            params![payload.status, published_at, now, id],
        )?;
        if updated == 0 {
            return Err(AppError::NotFound("文章不存在".into()));
        }
        let sql = format!("{POST_SELECT} WHERE p.id = ?1");
        Ok(Json(conn.query_row(&sql, params![id], row_to_post_summary)?))
    })
}

/// 管理端读取文章全文：允许草稿，且不增加阅读量（编辑页专用）
pub async fn admin_get_post(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Post>> {
    state.with_conn(|conn| {
        let sql = format!("{POST_SELECT} WHERE p.id = ?1");
        Ok(Json(conn.query_row(&sql, params![id], row_to_post)?))
    })
}

pub async fn admin_delete_post(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    state.with_conn(|conn| {
        let deleted = conn.execute("DELETE FROM posts WHERE id = ?1", params![id])?;
        if deleted == 0 {
            return Err(AppError::NotFound("文章不存在".into()));
        }
        Ok(StatusCode::NO_CONTENT)
    })
}
