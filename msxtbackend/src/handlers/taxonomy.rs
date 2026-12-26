use crate::{
    auth::AdminAuth,
    db::{row_to_category, unique_category_slug},
    error::{AppError, Result},
    models::{now_rfc3339, slugify, ArchiveGroup, ArchivePost, Category, CategoryPayload, Tag},
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use chrono::{DateTime, Datelike};
use rusqlite::{params, OptionalExtension};
use serde_json::json;
use std::collections::BTreeMap;

pub async fn list_categories(
    State(state): State<AppState>,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<Category>>> {
    let include_hidden = query.get("all").map(|v| v == "1" || v == "true").unwrap_or(false);
    let where_sql = if include_hidden { "" } else { "WHERE c.hidden = 0" };
    let sql = format!(
        "SELECT c.*, COUNT(p.id) AS post_count \
         FROM categories c LEFT JOIN posts p ON p.category_id = c.id AND p.status = 'published' \
         {where_sql} GROUP BY c.id ORDER BY c.sort_order ASC, c.id ASC"
    );
    state.with_conn(|conn| {
        let mut stmt = conn.prepare(&sql)?;
        let items = stmt
            .query_map([], row_to_category)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(items))
    })
}

pub async fn list_tags(State(state): State<AppState>) -> Result<Json<Vec<Tag>>> {
    state.with_conn(|conn| {
        let mut stmt = conn.prepare("SELECT tags FROM posts WHERE status = 'published'")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut counts: BTreeMap<String, i64> = BTreeMap::new();
        for row in rows {
            let raw = row?;
            let tags: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
            for tag in tags {
                *counts.entry(tag).or_insert(0) += 1;
            }
        }
        let mut items: Vec<Tag> = counts
            .into_iter()
            .map(|(name, count)| Tag { name, count })
            .collect();
        items.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));
        Ok(Json(items))
    })
}

pub async fn get_archive(State(state): State<AppState>) -> Result<Json<Vec<ArchiveGroup>>> {
    state.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT p.title, p.slug, p.published_at, c.name AS category_name \
             FROM posts p LEFT JOIN categories c ON c.id = p.category_id \
             WHERE p.status = 'published' AND p.published_at IS NOT NULL \
             ORDER BY p.published_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ArchivePost {
                title: r.get("title")?,
                slug: r.get("slug")?,
                published_at: r.get("published_at")?,
                category_name: r.get("category_name")?,
            })
        })?;
        let mut groups: BTreeMap<String, Vec<ArchivePost>> = BTreeMap::new();
        for row in rows {
            let post = row?;
            if let Some(ref date) = post.published_at {
                if let Ok(dt) = DateTime::parse_from_rfc3339(date) {
                    let key = format!("{:04}-{:02}", dt.year(), dt.month());
                    groups.entry(key).or_default().push(post);
                }
            }
        }
        let mut result: Vec<ArchiveGroup> = groups
            .into_iter()
            .rev()
            .map(|(key, posts)| {
                let (year, month) = key.split_once('-').unwrap_or(("", ""));
                ArchiveGroup {
                    count: posts.len() as i64,
                    label: format!("{year} 年 {} 月", month.trim_start_matches('0')),
                    year: year.to_string(),
                    month: month.to_string(),
                    posts,
                }
            })
            .collect();
        result.sort_by(|a, b| b.year.cmp(&a.year).then(b.month.cmp(&a.month)));
        Ok(Json(result))
    })
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[allow(dead_code)]
pub async fn get_rss(State(state): State<AppState>) -> Result<axum::response::Response> {
    use axum::http::{header, HeaderValue, StatusCode};
    use axum::response::Response;
    let (title, description) = state.with_conn(|conn| {
        let mut stmt = conn.prepare("SELECT key, value FROM settings WHERE key IN ('site_title', 'site_subtitle')")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut map = std::collections::HashMap::new();
        for row in rows {
            let (k, v) = row?;
            map.insert(k, v);
        }
        Ok::<_, AppError>((
            map.get("site_title").cloned().unwrap_or_else(|| "码上星途".into()),
            map.get("site_subtitle").cloned().unwrap_or_default(),
        ))
    })?;
    let posts = state.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT title, slug, summary, published_at FROM posts WHERE status = 'published' \
             ORDER BY published_at DESC LIMIT 30",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok::<_, AppError>(items)
    })?;
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><rss version="2.0"><channel>"#,
    );
    xml.push_str(&format!("<title>{}</title><description>{}</description>", xml_escape(&title), xml_escape(&description)));
    for (p_title, slug, summary, published) in posts {
        xml.push_str(&format!(
            "<item><title>{}</title><link>/blog/post/{}</link><guid>/blog/post/{}</guid><description>{}</description><pubDate>{}</pubDate></item>",
            xml_escape(&p_title),
            xml_escape(&slug),
            xml_escape(&slug),
            xml_escape(&summary),
            xml_escape(published.as_deref().unwrap_or(""))
        ));
    }
    xml.push_str("</channel></rss>");
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, HeaderValue::from_static("application/rss+xml; charset=utf-8"))
        .body(axum::body::Body::from(xml))
        .unwrap())
}

pub async fn get_stats(State(state): State<AppState>) -> Result<Json<serde_json::Value>> {
    state.with_conn(|conn| {
        let posts: i64 = conn.query_row(
            "SELECT COUNT(*) FROM posts WHERE status = 'published'",
            [],
            |r| r.get(0),
        )?;
        let categories: i64 = conn.query_row("SELECT COUNT(*) FROM categories", [], |r| r.get(0))?;
        let comments: i64 = conn.query_row(
            "SELECT COUNT(*) FROM comments WHERE status = 'approved'",
            [],
            |r| r.get(0),
        )?;
        let (views, likes): (i64, i64) = conn.query_row(
            "SELECT COALESCE(SUM(view_count), 0), COALESCE(SUM(like_count), 0) FROM posts",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let (visitors, site_views): (i64, i64) = conn.query_row(
            "SELECT COUNT(DISTINCT visitor_key), COUNT(*) FROM visit_logs",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut stmt = conn.prepare("SELECT tags FROM posts WHERE status = 'published'")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut tags = std::collections::HashSet::new();
        for row in rows {
            let parsed: Vec<String> = serde_json::from_str(&row?).unwrap_or_default();
            tags.extend(parsed);
        }
        let words: i64 = {
            let mut stmt = conn.prepare("SELECT content FROM posts WHERE status = 'published'")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut total = 0i64;
            for row in rows {
                total += row?.chars().count() as i64;
            }
            total
        };
        Ok(Json(json!({
            "posts": posts,
            "categories": categories,
            "tags": tags.len(),
            "words": words,
            "comments": comments,
            "views": views,
            "likes": likes,
            "visitors": visitors,
            "site_views": site_views
        })))
    })
}

pub async fn admin_create_category(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Json(payload): Json<CategoryPayload>,
) -> Result<(StatusCode, Json<Category>)> {
    let name = payload.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("分类名称不能为空".into()));
    }
    let desired = payload
        .slug
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(slugify)
        .unwrap_or_else(|| slugify(name));
    let parent_id = payload.parent_id.filter(|&p| p > 0);
    let hidden = payload.hidden.unwrap_or(false);
    let sort_order = payload.sort_order.unwrap_or(0);

    let id = state.with_conn(|conn| {
        if let Some(pid) = parent_id {
            let exists: Option<i64> = conn
                .query_row("SELECT id FROM categories WHERE id = ?1", params![pid], |r| r.get(0))
                .optional()?;
            if exists.is_none() {
                return Err(AppError::BadRequest("上级分类不存在".into()));
            }
        }
        let slug = unique_category_slug(conn, &desired, None)?;
        conn.execute(
            "INSERT INTO categories (name, slug, parent_id, hidden, sort_order, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![name, slug, parent_id, hidden as i64, sort_order, now_rfc3339()],
        )?;
        Ok(conn.last_insert_rowid())
    })?;

    let category = state.with_conn(|conn| {
        Ok(conn.query_row(
            "SELECT c.*, COUNT(p.id) AS post_count FROM categories c \
             LEFT JOIN posts p ON p.category_id = c.id AND p.status = 'published' \
             WHERE c.id = ?1 GROUP BY c.id",
            params![id],
            row_to_category,
        )?)
    })?;
    Ok((StatusCode::CREATED, Json(category)))
}

/// 部分字段更新（重命名 / 上级分类 / 隐藏 / 排序），与 VanBlog 的 updateCategory 行为一致
pub async fn admin_update_category(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<serde_json::Value>,
) -> Result<Json<Category>> {
    state.with_conn(|conn| {
        let current: Option<(String, String)> = conn
            .query_row("SELECT name, slug FROM categories WHERE id = ?1", params![id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let Some((old_name, old_slug)) = current else {
            return Err(AppError::NotFound("分类不存在".into()));
        };

        let name = payload.get("name").and_then(|v| v.as_str()).map(str::trim).unwrap_or(&old_name);
        if name.is_empty() {
            return Err(AppError::BadRequest("分类名称不能为空".into()));
        }
        let slug = match payload.get("slug").and_then(|v| v.as_str()) {
            Some(s) if !s.trim().is_empty() => unique_category_slug(conn, &slugify(s), Some(id))?,
            _ if name != old_name => unique_category_slug(conn, &slugify(name), Some(id))?,
            _ => old_slug,
        };

        let parent_id = match payload.get("parent_id") {
            Some(v) if v.is_null() || v == "" => None,
            Some(v) => {
                let pid = v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok()));
                if let Some(pid) = pid.filter(|&p| p > 0) {
                    if pid == id {
                        return Err(AppError::BadRequest("上级分类不能是自身".into()));
                    }
                    let exists: Option<i64> = conn
                        .query_row("SELECT id FROM categories WHERE id = ?1", params![pid], |r| r.get(0))
                        .optional()?;
                    if exists.is_none() {
                        return Err(AppError::BadRequest("上级分类不存在".into()));
                    }
                    Some(pid)
                } else {
                    None
                }
            }
            None => {
                let cur: Option<i64> = conn.query_row(
                    "SELECT parent_id FROM categories WHERE id = ?1", params![id], |r| r.get(0),
                )?;
                cur
            }
        };

        let hidden: i64 = match payload.get("hidden").or_else(|| payload.get("hide")) {
            Some(v) => i64::from(v.as_bool().unwrap_or(false)),
            None => conn.query_row(
                "SELECT hidden FROM categories WHERE id = ?1", params![id], |r| r.get(0),
            )?,
        };
        let sort_order: i64 = match payload.get("sort_order") {
            Some(v) => v.as_i64().unwrap_or(0),
            None => conn.query_row(
                "SELECT sort_order FROM categories WHERE id = ?1", params![id], |r| r.get(0),
            )?,
        };
        conn.execute(
            "UPDATE categories SET name = ?1, slug = ?2, parent_id = ?3, hidden = ?4, sort_order = ?5 WHERE id = ?6",
            params![name, slug, parent_id, hidden, sort_order, id],
        )?;
        Ok(())
    })?;

    let category = state.with_conn(|conn| {
        Ok(conn.query_row(
            "SELECT c.*, COUNT(p.id) AS post_count FROM categories c \
             LEFT JOIN posts p ON p.category_id = c.id AND p.status = 'published' \
             WHERE c.id = ?1 GROUP BY c.id",
            params![id],
            row_to_category,
        )?)
    })?;
    Ok(Json(category))
}

/// 分类排序（顺序提交 id 列表）
pub async fn admin_reorder_categories(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Json(payload): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>> {
    let ids: Vec<i64> = payload
        .get("ids")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_i64()).collect())
        .unwrap_or_default();
    state.with_conn(|conn| {
        for (index, id) in ids.iter().enumerate() {
            conn.execute(
                "UPDATE categories SET sort_order = ?1 WHERE id = ?2",
                params![index as i64, id],
            )?;
        }
        Ok(())
    })?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn admin_delete_category(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    state.with_conn(|conn| {
        let deleted = conn.execute("DELETE FROM categories WHERE id = ?1", params![id])?;
        if deleted == 0 {
            return Err(AppError::NotFound("分类不存在".into()));
        }
        Ok(StatusCode::NO_CONTENT)
    })
}
