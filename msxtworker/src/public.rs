//! 公开 API：首页/博客/详情/归档/评论/点赞/表情回应/访问统计。
//! 所有查询都走 D1 预编译参数绑定，外部输入绝不拼进 SQL。

use crate::d1::{build_post_query, integer, text, D1Repo, COMMENT_SELECT, POST_SELECT};
use crate::security::{client_ip, AppError, AppState, ApiResult};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

pub fn werr(e: impl std::fmt::Display) -> AppError {
    AppError::internal(e.to_string())
}

pub fn now_rfc3339() -> String {
    Utc::now().to_rfc3339()
}

pub fn fix_post(v: &mut Value) {
    if let Some(obj) = v.as_object_mut() {
        if let Some(tags) = obj.get("tags").and_then(|t| t.as_str()) {
            let parsed: Vec<String> = serde_json::from_str(tags).unwrap_or_default();
            obj.insert("tags".into(), json!(parsed));
        }
    }
}

pub fn fix_posts(items: &mut [Value]) {
    for v in items {
        fix_post(v);
    }
}

pub const PUBLIC_SETTING_KEYS: [&str; 29] = [
    "site_title", "site_subtitle", "author_name", "author_bio", "author_avatar", "author_banner",
    "github_url", "email", "icp", "comment_moderation", "posts_per_page", "hero_greeting",
    "hero_name", "hero_wave", "hero_title", "hero_subtitle", "hero_tagline", "hero_badge_line1",
    "hero_badge_line2", "hero_badge_en", "hero_badge_image", "contact_url", "blog_url",
    "source_url", "storage_type", "site_created_at", "r2_public_base_url", "r2_bucket", "r2_endpoint",
];

#[worker::send]
pub async fn settings_public(db: &D1Repo) -> ApiResult<Value> {
    let rows: Vec<Value> = db.all("SELECT key, value FROM settings", &[]).await.map_err(werr)?;
    let mut map = serde_json::Map::new();
    for r in rows {
        let k = r.get("key").and_then(|v| v.as_str()).unwrap_or("");
        if PUBLIC_SETTING_KEYS.contains(&k) {
            map.insert(k.to_string(), r.get("value").cloned().unwrap_or(Value::Null));
        }
    }
    if let Some(v) = map.get("comment_moderation") {
        map.insert("comment_moderation".into(), json!(v.as_str() == Some("true")));
    }
    if let Some(v) = map.get("posts_per_page") {
        map.insert("posts_per_page".into(), json!(v.as_str().and_then(|x| x.parse::<i64>().ok()).unwrap_or(8)));
    }
    Ok(Value::Object(map))
}

#[worker::send]
pub async fn categories_public(db: &D1Repo) -> ApiResult<Vec<Value>> {
    db.all(
        "SELECT c.*, COUNT(p.id) AS post_count FROM categories c \
         LEFT JOIN posts p ON p.category_id = c.id AND p.status = 'published' \
         WHERE c.hidden = 0 GROUP BY c.id ORDER BY c.sort_order ASC, c.id ASC",
        &[],
    )
    .await
    .map_err(werr)
}

#[worker::send]
pub async fn contacts_public(db: &D1Repo) -> ApiResult<Vec<Value>> {
    db.all("SELECT id, label, value, type FROM contacts ORDER BY id ASC", &[]).await.map_err(werr)
}

#[worker::send]
pub async fn projects_public(db: &D1Repo) -> ApiResult<Vec<Value>> {
    db.all("SELECT * FROM projects ORDER BY sort_order ASC, id ASC", &[]).await.map_err(werr)
}

#[worker::send]
pub async fn tags_public(db: &D1Repo) -> ApiResult<Vec<Value>> {
    let rows: Vec<Value> = db.all("SELECT tags FROM posts WHERE status = 'published'", &[]).await.map_err(werr)?;
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for r in rows {
        let raw = r.get("tags").and_then(|v| v.as_str()).unwrap_or("");
        let tags: Vec<String> = serde_json::from_str(raw).unwrap_or_default();
        for t in tags {
            *counts.entry(t).or_insert(0) += 1;
        }
    }
    let mut items: Vec<Value> = counts
        .into_iter()
        .map(|(name, count)| json!({ "name": name, "count": count }))
        .collect();
    items.sort_by(|a, b| b["count"].as_i64().cmp(&a["count"].as_i64()).then(a["name"].as_str().cmp(&b["name"].as_str())));
    Ok(items)
}

#[worker::send]
pub async fn stats_public(db: &D1Repo) -> ApiResult<Value> {
    let cats = categories_public(db).await?.len();
    let tags = tags_public(db).await?.len();
    let posts: Option<Value> = db
        .first("SELECT COUNT(*) AS posts, COALESCE(SUM(view_count),0) AS views, COALESCE(SUM(like_count),0) AS likes FROM posts WHERE status='published'", &[])
        .await
        .map_err(werr)?;
    let comments: Option<Value> = db
        .first("SELECT COUNT(*) AS comments FROM comments WHERE status='approved'", &[])
        .await
        .map_err(werr)?;
    let visits: Option<Value> = db
        .first("SELECT COUNT(DISTINCT visitor_key) AS visitors, COUNT(*) AS site_views FROM visit_logs", &[])
        .await
        .map_err(werr)?;
    let mut words = 0usize;
    let contents: Vec<Value> = db.all("SELECT content FROM posts WHERE status = 'published'", &[]).await.map_err(werr)?;
    for r in contents {
        words += r.get("content").and_then(|v| v.as_str()).unwrap_or("").chars().count();
    }
    Ok(json!({
        "posts": posts.as_ref().and_then(|v| v.get("posts").and_then(|x| x.as_i64())).unwrap_or(0),
        "categories": cats,
        "tags": tags,
        "words": words,
        "comments": comments.as_ref().and_then(|v| v.get("comments").and_then(|x| x.as_i64())).unwrap_or(0),
        "views": posts.as_ref().and_then(|v| v.get("views").and_then(|x| x.as_i64())).unwrap_or(0),
        "likes": posts.as_ref().and_then(|v| v.get("likes").and_then(|x| x.as_i64())).unwrap_or(0),
        "visitors": visits.as_ref().and_then(|v| v.get("visitors").and_then(|x| x.as_i64())).unwrap_or(0),
        "site_views": visits.as_ref().and_then(|v| v.get("site_views").and_then(|x| x.as_i64())).unwrap_or(0),
    }))
}

#[worker::send]
pub async fn archive_public(db: &D1Repo) -> ApiResult<Vec<Value>> {
    let posts: Vec<Value> = db
        .all(&format!("{POST_SELECT} WHERE p.status = 'published' ORDER BY COALESCE(p.published_at, p.created_at) DESC, p.id DESC"), &[])
        .await
        .map_err(werr)?;
    let mut groups: BTreeMap<(String, String), Vec<Value>> = BTreeMap::new();
    for p in posts {
        let date = p.get("published_at").and_then(|v| v.as_str()).filter(|s| !s.is_empty())
            .or_else(|| p.get("created_at").and_then(|v| v.as_str())).unwrap_or("");
        if date.len() >= 7 {
            groups.entry((date[..4].into(), date[5..7].into())).or_default().push(json!({
                "title": p.get("title"), "slug": p.get("slug"),
                "published_at": p.get("published_at"), "category_name": p.get("category_name")
            }));
        }
    }
    Ok(groups.into_iter().rev().map(|((year, month), items)| json!({
        "year": year, "month": month,
        "label": format!("{year} 年 {}", month.trim_start_matches('0')),
        "count": items.len(), "posts": items
    })).collect())
}

pub const EMOJIS: [&str; 6] = ["👍", "❤️", "😄", "🎉", "🤔", "👀"];

#[worker::send]
pub async fn reactions_for_post(db: &D1Repo, slug: &str) -> ApiResult<Vec<Value>> {
    let row: Option<Value> = db.first("SELECT id FROM posts WHERE slug = ?1", &[text(slug)]).await.map_err(werr)?;
    let mut counts: HashMap<String, i64> = HashMap::new();
    if let Some(id) = row.and_then(|r| r.get("id").and_then(|v| v.as_i64())) {
        let rows: Vec<Value> = db.all("SELECT emoji, count FROM post_reactions WHERE post_id = ?1", &[integer(id)]).await.map_err(werr)?;
        for r in rows {
            if let (Some(e), Some(c)) = (r.get("emoji").and_then(|v| v.as_str()), r.get("count").and_then(|v| v.as_i64())) {
                counts.insert(e.to_string(), c);
            }
        }
    }
    Ok(EMOJIS.iter().map(|e| json!({ "emoji": e, "count": counts.get(*e).copied().unwrap_or(0) })).collect())
}

async fn public_data(state: &AppState, full: bool) -> ApiResult<Value> {
    let db = &state.db;
    let settings = settings_public(db).await?;
    let categories = categories_public(db).await?;
    let projects = projects_public(db).await?;
    let contacts = contacts_public(db).await?;
    let tags = tags_public(db).await?;
    let stats = stats_public(db).await?;
    let mut data = json!({
        "generated_at": now_rfc3339(),
        "settings": settings,
        "categories": categories,
        "tags": tags,
        "projects": projects,
        "contacts": contacts,
        "stats": stats,
        "auth": {
            "image_captcha": true,
            "slide_captcha": true,
            "mail_enabled": state.mail_enabled(),
            "turnstile_site_key": state.turnstile_site_key
        }
    });
    if full {
        let mut posts: Vec<Value> = db
            .all(&format!("{POST_SELECT} WHERE p.status = 'published' ORDER BY p.pinned DESC, p.featured DESC, COALESCE(p.published_at, p.created_at) DESC, p.id DESC"), &[])
            .await
            .map_err(werr)?;
        fix_posts(&mut posts);
        let words: usize = posts.iter().filter_map(|p| p.get("content").and_then(|v| v.as_str())).map(|s| s.chars().count()).sum();
        data["stats"]["words"] = json!(words);
        let mut comments: Vec<Value> = db
            .all(&format!("{COMMENT_SELECT} WHERE cm.status = 'approved' ORDER BY cm.created_at DESC"), &[])
            .await
            .map_err(werr)?;
        for c in &mut comments {
            if let Some(obj) = c.as_object_mut() {
                obj.insert("email".into(), json!(""));
            }
        }
        let archive = archive_public(db).await?;
        let mut reactions = serde_json::Map::new();
        for p in &posts {
            if let Some(slug) = p.get("slug").and_then(|v| v.as_str()) {
                reactions.insert(slug.to_string(), json!(reactions_for_post(db, slug).await?));
            }
        }
        data["posts"] = json!(posts);
        data["comments"] = json!(comments);
        data["archive"] = json!(archive);
        data["reactions"] = json!(reactions);
    }
    Ok(data)
}

#[worker::send]
pub async fn bootstrap(State(state): State<AppState>) -> ApiResult<Response> {
    let data = public_data(&state, false).await?;
    let mut resp = Json(data).into_response();
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=60, stale-while-revalidate=300"),
    );
    Ok(resp)
}

#[worker::send]
pub async fn snapshot(State(state): State<AppState>) -> ApiResult<Response> {
    let data = public_data(&state, true).await?;
    let mut resp = Json(data).into_response();
    // 刷新静态快照时必须拿到 D1 实时状态，禁止任何中间缓存
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    Ok(resp)
}

/// KV 中的「一键发布」公开快照键：整份 JSON 单次写入，原子替换，避免半新半旧。
pub const KV_PUBLIC_SNAPSHOT: &str = "public:snapshot";

/// 管理员点击「发布公开快照」时调用：D1 单一真源 -> 整份公开数据写入 KV。
/// 匿名访客随后每次访问只需 1 次轻量 KV 读（不查 D1），即可看到最新内容。
#[worker::send]
pub async fn publish_public_snapshot(state: &AppState) -> ApiResult<Value> {
    let data = public_data(state, true).await?;
    let body = serde_json::to_string(&data).map_err(werr)?;
    let builder = state.kv.put(KV_PUBLIC_SNAPSHOT, &body).map_err(werr)?;
    builder.execute().await.map_err(werr)?;
    Ok(json!({
        "generated_at": data.get("generated_at").cloned().unwrap_or(Value::Null),
        "posts": data.get("posts").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0),
        "mode": "kv"
    }))
}

/// 读取当前已发布的 KV 快照元信息，供后台显示「上次发布时间」。
#[worker::send]
pub async fn published_snapshot_meta(state: &AppState) -> ApiResult<Value> {
    match state.kv.get(KV_PUBLIC_SNAPSHOT).text().await {
        Ok(Some(body)) => {
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            Ok(json!({
                "mode": "kv",
                "published_at": v.get("generated_at").cloned().unwrap_or(Value::Null),
                "post_count": v.get("posts").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0),
            }))
        }
        _ => Ok(json!({ "mode": "kv", "published_at": null, "post_count": 0 })),
    }
}

/// 匿名访客的增量同步入口：只读 KV，不查 D1。
/// 尚未点击过「发布公开快照」时返回 204，前端沿用构建期静态快照（0 次 D1 查询）。
#[worker::send]
pub async fn snapshot_live(State(state): State<AppState>) -> ApiResult<Response> {
    let body = match state.kv.get(KV_PUBLIC_SNAPSHOT).text().await {
        Ok(Some(b)) => b,
        _ => return Ok(StatusCode::NO_CONTENT.into_response()),
    };
    let mut resp = body.into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    // 仅浏览器短缓存：SPA 内跳转不重复请求，后台重新发布后 1 分钟内即可全网可见
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=60"),
    );
    Ok(resp)
}

#[worker::send]
pub async fn list_posts(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let get = |k: &str| q.get(k).map(|s| s.as_str());
    let (count_sql, list_sql, binds) = build_post_query(get("category"), get("tag"), get("q"), get("sort"));
    let default_size = settings_public(&state.db)
        .await?
        .get("posts_per_page")
        .and_then(|v| v.as_i64())
        .unwrap_or(8);
    let page = q.get("page").and_then(|v| v.parse::<i64>().ok()).unwrap_or(1).max(1);
    let page_size = q.get("page_size").and_then(|v| v.parse::<i64>().ok()).unwrap_or(default_size).clamp(1, 100);
    let offset = (page - 1) * page_size;
    let mut args: Vec<crate::d1::D1Type<'_>> = binds.iter().map(|s| text(s.as_str())).collect();
    let total: i64 = state.db.first::<Value>(&count_sql, &args).await.map_err(werr)?
        .and_then(|v| v.get("total").and_then(|x| x.as_i64())).unwrap_or(0);
    args.push(integer(page_size));
    args.push(integer(offset));
    let mut items: Vec<Value> = state.db.all(&list_sql, &args).await.map_err(werr)?;
    // 列表只返回摘要（去掉正文），与本地 PostSummary 一致
    for item in &mut items {
        if let Some(obj) = item.as_object_mut() {
            obj.remove("content");
            obj.remove("category_id");
            if let Some(tags) = obj.get("tags").and_then(|t| t.as_str()) {
                obj.insert("tags".into(), json!(serde_json::from_str::<Vec<String>>(tags).unwrap_or_default()));
            }
        }
    }
    Ok(Json(json!({
        "items": items, "total": total, "page": page,
        "page_size": page_size, "total_pages": (total + page_size - 1) / page_size
    })))
}

#[worker::send]
pub async fn get_post(State(state): State<AppState>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let sql = format!("{POST_SELECT} WHERE p.slug = ?1 AND p.status = 'published'");
    let mut post: Value = state.db.first(&sql, &[text(&slug)]).await.map_err(werr)?
        .ok_or_else(|| AppError::not_found("文章不存在"))?;
    fix_post(&mut post);
    if let Some(id) = post.get("id").and_then(|v| v.as_i64()) {
        state.db.run("UPDATE posts SET view_count = view_count + 1 WHERE id = ?1", &[integer(id)]).await.map_err(werr)?;
        if let Some(views) = post.get("view_count").and_then(|v| v.as_i64()) {
            post["view_count"] = json!(views + 1);
        }
    }
    Ok(Json(post))
}

#[worker::send]
pub async fn like_post(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    body: Option<Json<Value>>,
) -> ApiResult<Json<Value>> {
    let liked = body.and_then(|Json(v)| v.get("liked").and_then(|x| x.as_bool())).unwrap_or(true);
    let sql = if liked {
        "UPDATE posts SET like_count = like_count + 1 WHERE slug = ?1 AND status = 'published'"
    } else {
        "UPDATE posts SET like_count = MAX(0, like_count - 1) WHERE slug = ?1 AND status = 'published'"
    };
    let res = state.db.run(sql, &[text(&slug)]).await.map_err(werr)?;
    if res.meta().map_err(werr)?.and_then(|m| m.rows_written).unwrap_or(0) == 0 {
        return Err(AppError::not_found("文章不存在"));
    }
    let row: Option<Value> = state.db.first("SELECT like_count FROM posts WHERE slug = ?1", &[text(&slug)]).await.map_err(werr)?;
    Ok(Json(json!({ "like_count": row.and_then(|v| v.get("like_count").and_then(|x| x.as_i64())).unwrap_or(0), "liked": liked })))
}

#[worker::send]
pub async fn list_post_comments(State(state): State<AppState>, Path(slug): Path<String>) -> ApiResult<Response> {
    let sql = format!("{COMMENT_SELECT} WHERE p.slug = ?1 AND cm.status = 'approved' ORDER BY cm.created_at ASC, cm.id ASC");
    let rows: Vec<Value> = state.db.all(&sql, &[text(&slug)]).await.map_err(werr)?;
    let mut resp = Json(rows).into_response();
    // 评论必须实时：禁止 CDN / 浏览器缓存旧列表，保证轮询能拿到别人刚发的评论
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    Ok(resp)
}

fn validate_website(raw: &str) -> ApiResult<String> {
    let v = raw.trim();
    if v.is_empty() { return Ok(String::new()); }
    if v.len() > 120 || !(v.starts_with("https://") || v.starts_with("http://")) {
        return Err(AppError::bad("网址需以 http:// 或 https:// 开头"));
    }
    let parsed = url::Url::parse(v).map_err(|_| AppError::bad("网址格式不正确"))?;
    if parsed.host_str().is_none() { return Err(AppError::bad("网址格式不正确")); }
    Ok(v.to_string())
}

#[worker::send]
pub async fn create_comment(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Json(p): Json<Value>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let s = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let author = s("author");
    let content = s("content");
    let email = s("email");
    let website = validate_website(&s("website"))?;
    let device: String = s("device").chars().filter(|c| !c.is_control()).take(60).collect();
    if author.is_empty() || author.chars().count() > 40 { return Err(AppError::bad("昵称长度需在 1～40 个字符之间")); }
    if content.is_empty() || content.chars().count() > 2000 { return Err(AppError::bad("评论内容需在 1～2000 个字符之间")); }
    if email.len() > 120 { return Err(AppError::bad("邮箱地址过长")); }

    let ip = client_ip(&headers);
    let key = format!("comment:{ip}");
    let row: Option<Value> = state.db.first("SELECT failures AS c, updated_at AS t FROM login_lockouts WHERE scope = ?1", &[text(&key)]).await.map_err(werr)?;
    if let Some(r) = row {
        let count = r.get("c").and_then(|v| v.as_i64()).unwrap_or(0);
        let at = r.get("t").and_then(|v| v.as_i64()).unwrap_or(0);
        let now = Utc::now().timestamp();
        if count >= 6 && now - at < 600 { return Err(AppError::rate_limited(600 - (now - at))); }
    }

    let post: Option<Value> = state.db.first("SELECT id FROM posts WHERE slug = ?1 AND status = 'published'", &[text(&slug)]).await.map_err(werr)?;
    let post_id = post.and_then(|v| v.get("id").and_then(|x| x.as_i64())).ok_or_else(|| AppError::not_found("文章不存在"))?;
    let parent_id = p.get("parent_id").and_then(|v| v.as_i64()).filter(|&id| id > 0);
    if let Some(pid) = parent_id {
        let ok: Option<Value> = state.db.first("SELECT id FROM comments WHERE id = ?1 AND post_id = ?2 AND status = 'approved'", &[integer(pid), integer(post_id)]).await.map_err(werr)?;
        if ok.is_none() { return Err(AppError::bad("要回复的评论不存在")); }
    }
    let settings = settings_public(&state.db).await?;
    let moderation = settings.get("comment_moderation").and_then(|v| v.as_bool()).unwrap_or(false);
    let status = if moderation { "pending" } else { "approved" };
    let res = state.db.run(
        "INSERT INTO comments (post_id, author, email, website, parent_id, device, content, status, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        &[integer(post_id), text(&author), text(&email), text(&website),
          parent_id.map(integer).unwrap_or(crate::d1::D1Type::Null), text(&device), text(&content), text(status), text(&now_rfc3339())],
    ).await.map_err(werr)?;
    let id = res.meta().map_err(werr)?.and_then(|m| m.last_row_id).unwrap_or(0);
    state.db.run(
        "INSERT INTO login_lockouts (scope, failures, updated_at) VALUES (?1, 1, ?2) ON CONFLICT(scope) DO UPDATE SET failures = failures + 1, updated_at = ?2",
        &[text(&key), integer(Utc::now().timestamp())],
    ).await.map_err(werr)?;
    let sql = format!("{COMMENT_SELECT} WHERE cm.id = ?1");
    let comment: Value = state.db.first(&sql, &[integer(id)]).await.map_err(werr)?.ok_or_else(|| AppError::internal("评论创建失败"))?;
    Ok((StatusCode::CREATED, Json(comment)))
}

#[worker::send]
pub async fn like_comment(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(p): Json<Value>,
) -> ApiResult<Json<Value>> {
    let liked = p.get("liked").and_then(|v| v.as_bool()).unwrap_or(true);
    let sql = if liked {
        "UPDATE comments SET like_count = like_count + 1 WHERE id = ?1"
    } else {
        "UPDATE comments SET like_count = MAX(0, like_count - 1) WHERE id = ?1"
    };
    state.db.run(sql, &[integer(id)]).await.map_err(werr)?;
    let row: Option<Value> = state.db.first("SELECT like_count FROM comments WHERE id = ?1", &[integer(id)]).await.map_err(werr)?;
    Ok(Json(json!({ "like_count": row.and_then(|v| v.get("like_count").and_then(|x| x.as_i64())).unwrap_or(0), "liked": liked })))
}

#[worker::send]
pub async fn get_reactions(State(state): State<AppState>, Path(slug): Path<String>) -> ApiResult<Json<Vec<Value>>> {
    Ok(Json(reactions_for_post(&state.db, &slug).await?))
}

#[worker::send]
pub async fn post_reaction(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Json(p): Json<Value>,
) -> ApiResult<Json<Vec<Value>>> {
    let emoji = p.get("emoji").and_then(|v| v.as_str()).unwrap_or("");
    if !EMOJIS.contains(&emoji) { return Err(AppError::bad("不支持的表情")); }
    let delta = if p.get("liked").and_then(|v| v.as_bool()).unwrap_or(true) { 1 } else { -1 };
    let post: Option<Value> = state.db.first("SELECT id FROM posts WHERE slug = ?1 AND status = 'published'", &[text(&slug)]).await.map_err(werr)?;
    let pid = post.and_then(|v| v.get("id").and_then(|x| x.as_i64())).ok_or_else(|| AppError::not_found("文章不存在"))?;
    state.db.run(
        "INSERT INTO post_reactions (post_id, emoji, count) VALUES (?1, ?2, MAX(0, ?3)) \
         ON CONFLICT(post_id, emoji) DO UPDATE SET count = MAX(0, count + ?3)",
        &[integer(pid), text(emoji), integer(delta)],
    ).await.map_err(werr)?;
    Ok(Json(reactions_for_post(&state.db, &slug).await?))
}

#[worker::send]
pub async fn list_categories(State(state): State<AppState>) -> ApiResult<Json<Vec<Value>>> {
    Ok(Json(categories_public(&state.db).await?))
}

#[worker::send]
pub async fn list_tags(State(state): State<AppState>) -> ApiResult<Json<Vec<Value>>> {
    Ok(Json(tags_public(&state.db).await?))
}

#[worker::send]
pub async fn get_archive(State(state): State<AppState>) -> ApiResult<Json<Vec<Value>>> {
    Ok(Json(archive_public(&state.db).await?))
}

#[worker::send]
pub async fn get_stats(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(stats_public(&state.db).await?))
}

#[worker::send]
pub async fn list_projects(State(state): State<AppState>) -> ApiResult<Json<Vec<Value>>> {
    Ok(Json(projects_public(&state.db).await?))
}

#[worker::send]
pub async fn list_contacts(State(state): State<AppState>) -> ApiResult<Json<Vec<Value>>> {
    Ok(Json(contacts_public(&state.db).await?))
}

#[worker::send]
pub async fn record_visit(State(state): State<AppState>, Json(p): Json<Value>) -> ApiResult<Json<Value>> {
    let key: String = p.get("visitor_key").and_then(|v| v.as_str()).unwrap_or("")
        .chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect();
    if key.len() < 8 { return Err(AppError::bad("缺少有效的访客标识")); }
    let path: String = p.get("path").and_then(|v| v.as_str()).unwrap_or("").chars().take(200).collect();
    let day = Utc::now().format("%Y-%m-%d").to_string();
    state.db.run(
        "INSERT INTO visit_logs (day, visitor_key, path, created_at) VALUES (?1, ?2, ?3, ?4)",
        &[text(&day), text(&key), text(&path), text(&now_rfc3339())],
    ).await.map_err(werr)?;
    let row: Option<Value> = state.db.first("SELECT COUNT(DISTINCT visitor_key) AS visitors, COUNT(*) AS site_views FROM visit_logs", &[]).await.map_err(werr)?;
    Ok(Json(json!({
        "visitors": row.as_ref().and_then(|v| v.get("visitors").and_then(|x| x.as_i64())).unwrap_or(0),
        "site_views": row.as_ref().and_then(|v| v.get("site_views").and_then(|x| x.as_i64())).unwrap_or(0),
        "today": day
    })))
}
