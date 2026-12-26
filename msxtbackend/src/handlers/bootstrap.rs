//! 省请求接口：把首页/博客所需的公开数据合并为 1 次响应，
//! 并提供完整公开快照供构建静态 JSON（Cloudflare Static Assets，0 次 Worker 请求）。

use crate::{
    auth::AdminAuth,
    db::{
        get_settings, row_to_category, row_to_comment, row_to_contact, row_to_post,
        row_to_project, COMMENT_SELECT, POST_SELECT,
    },
    error::Result,
    models::{now_rfc3339, Post},
    state::AppState,
};
use axum::{
    extract::State,
    http::{header, HeaderValue},
    response::IntoResponse,
    Json,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

fn public_data(state: &AppState, full: bool) -> Result<serde_json::Value> {
    state.with_conn(|conn| {
        let settings = get_settings(conn)?;

        let mut stmt = conn.prepare(
            "SELECT c.*, COUNT(p.id) AS post_count \
             FROM categories c LEFT JOIN posts p ON p.category_id = c.id AND p.status = 'published' \
             WHERE c.hidden = 0 \
             GROUP BY c.id ORDER BY c.sort_order ASC, c.id ASC",
        )?;
        let categories = stmt
            .query_map([], row_to_category)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut stmt = conn.prepare("SELECT * FROM projects ORDER BY sort_order ASC, id ASC")?;
        let projects = stmt
            .query_map([], row_to_project)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut stmt = conn.prepare(
            "SELECT id, label, value, type FROM contacts ORDER BY id ASC",
        )?;
        let contacts = stmt
            .query_map([], row_to_contact)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut stmt = conn.prepare("SELECT tags FROM posts WHERE status = 'published'")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut tag_counts: BTreeMap<String, i64> = BTreeMap::new();
        let mut tag_set: HashSet<String> = HashSet::new();
        let mut words = 0usize;
        for row in rows {
            let raw = row?;
            let tags: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
            for tag in tags {
                tag_set.insert(tag.clone());
                *tag_counts.entry(tag).or_insert(0) += 1;
            }
        }
        let mut tags: Vec<_> = tag_counts
            .into_iter()
            .map(|(name, count)| json!({ "name": name, "count": count }))
            .collect();
        tags.sort_by(|a, b| {
            b["count"]
                .as_i64()
                .cmp(&a["count"].as_i64())
                .then(a["name"].as_str().cmp(&b["name"].as_str()))
        });

        let posts_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM posts WHERE status = 'published'",
            [],
            |r| r.get(0),
        )?;
        let comments_count: i64 = conn.query_row(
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

        let mut data = json!({
            "generated_at": now_rfc3339(),
            "settings": settings,
            "categories": categories,
            "tags": tags,
            "projects": projects,
            "contacts": contacts,
            "stats": {
                "posts": posts_count,
                "categories": categories.len(),
                "tags": tag_set.len(),
                "words": words,
                "comments": comments_count,
                "views": views,
                "likes": likes,
                "visitors": visitors,
                "site_views": site_views
            },
            "auth": {
                "image_captcha": true,
                "slide_captcha": true,
                "mail_enabled": state.security.mailer.enabled(),
                "turnstile_site_key": state.security.turnstile_site_key
            }
        });

        if full {
            let mut stmt = conn.prepare(&format!(
                "{POST_SELECT} WHERE p.status = 'published' ORDER BY p.pinned DESC, p.featured DESC, COALESCE(p.published_at, p.created_at) DESC, p.id DESC"
            ))?;
            let posts: Vec<Post> = stmt
                .query_map([], row_to_post)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for p in &posts {
                words += p.content.chars().count();
            }
            data["stats"]["words"] = json!(words);

            let mut stmt = conn.prepare(&format!(
                "{COMMENT_SELECT} WHERE cm.status = 'approved' ORDER BY cm.created_at DESC"
            ))?;
            let mut comments = stmt
                .query_map([], row_to_comment)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for c in &mut comments {
                c.email = String::new();
            }

            let mut groups: BTreeMap<(String, String), Vec<Value>> = BTreeMap::new();
            for p in &posts {
                let date = p.published_at.as_deref().or(Some(p.created_at.as_str())).unwrap_or("");
                if date.len() >= 7 {
                    groups
                        .entry((date[..4].to_string(), date[5..7].to_string()))
                        .or_default()
                        .push(json!({
                            "title": p.title,
                            "slug": p.slug,
                            "published_at": p.published_at,
                            "category_name": p.category_name
                        }));
                }
            }
            let archive: Vec<Value> = groups
                .into_iter()
                .rev()
                .map(|((year, month), items)| {
                    json!({
                        "year": year,
                        "month": month,
                        "label": format!("{year} 年 {}", month.trim_start_matches('0')),
                        "count": items.len(),
                        "posts": items
                    })
                })
                .collect();

            let reactions: std::collections::BTreeMap<String, Vec<Value>> = posts
                .iter()
                .map(|p| {
                    let items = crate::handlers::reactions::reactions_for_post(conn, &p.slug)?
                        .into_iter()
                        .map(|r| json!({ "emoji": r.emoji, "count": r.count }))
                        .collect();
                    Ok((p.slug.clone(), items))
                })
                .collect::<Result<std::collections::BTreeMap<String, Vec<Value>>>>()?;

            data["posts"] = json!(posts);
            data["comments"] = json!(comments);
            data["archive"] = json!(archive);
            data["reactions"] = json!(reactions);
        }
        Ok(data)
    })
}

/// GET /api/bootstrap -> 一次拿齐全部公开基础数据（替代 settings/categories/tags/stats/projects/contacts 6 次请求）
pub async fn bootstrap(State(state): State<AppState>) -> Result<impl IntoResponse> {
    let data = public_data(&state, false)?;
    let mut resp = Json(data).into_response();
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=60, stale-while-revalidate=300"),
    );
    Ok(resp)
}

/// GET /api/snapshot -> 完整公开静态快照，供 scripts/gen-snapshot.mjs 生成 /data/bootstrap.json
pub async fn snapshot(State(state): State<AppState>) -> Result<Json<serde_json::Value>> {
    Ok(Json(public_data(&state, true)?))
}

/// 本地模式没有 KV 公开快照层：后台按钮给出明确提示，引导执行 npm run snapshot
pub async fn snapshot_status(_: AdminAuth) -> Json<Value> {
    Json(json!({ "mode": "local", "published_at": null, "post_count": 0 }))
}

pub async fn publish_snapshot(_: AdminAuth) -> Json<Value> {
    Json(json!({
        "mode": "local",
        "published": true,
        "generated_at": now_rfc3339(),
        "message": "本地模式实时读 SQLite，无需发布快照；静态快照请执行 npm run snapshot"
    }))
}
