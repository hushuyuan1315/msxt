//! R2 文件传输：分片上传、断点续传、秒传去重、SHA-256 无损校验、Range 下载、文件管理。

use crate::d1::{integer, text};
use crate::public::{now_rfc3339, settings_public, werr};
use crate::quota::{reserve, quota_status, release};
use crate::security::{require_admin, AppError, AppState, ApiResult};

fn bucket(state: &AppState) -> ApiResult<&worker::Bucket> {
    state
        .bucket
        .as_ref()
        .map(|b| &**b)
        .ok_or_else(|| AppError::bad("R2 存储尚未在 Cloudflare 控制台启用"))
}
use axum::body::{to_bytes, Body};
use axum::extract::{Multipart, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use uuid::Uuid;

/// 对明确未落盘的结果退回字节。网络错误无法确认是否落盘，留待对账。
#[worker::send]
async fn put_budgeted(
    state: &AppState, key: &str, data: Vec<u8>, followup_reads: i64,
) -> ApiResult<worker::Object> {
    let size = data.len() as i64;
    reserve(state, size, 1, followup_reads).await?;
    match bucket(state)?.put(key, data).execute().await.map_err(werr)? {
        Some(object) => Ok(object),
        None => {
            let id = format!("cancel:{}", Uuid::new_v4().simple());
            release(state, &id, size).await?;
            Err(AppError::internal("R2 未执行写入"))
        }
    }
}

const ALLOWED_EXTS: [&str; 25] = [
    "png", "jpg", "jpeg", "gif", "webp", "avif", "svg", "ico", "bmp",
    "mp4", "webm", "mp3", "wav", "pdf", "zip", "rar", "7z", "tar", "gz",
    "doc", "docx", "xls", "xlsx", "txt", "md",
];

fn safe_ext(filename: &str) -> ApiResult<String> {
    let ext = filename.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if ALLOWED_EXTS.contains(&ext.as_str()) {
        Ok(ext)
    } else {
        Err(AppError::bad("不支持的文件类型"))
    }
}

fn safe_key(name: &str) -> ApiResult<String> {
    if name.is_empty() || name.contains("..") || name.starts_with('.') || name.contains('/') || name.contains('\\') {
        return Err(AppError::bad("无效的文件名"));
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) {
        return Err(AppError::bad("文件名包含非法字符"));
    }
    Ok(name.to_string())
}

fn hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn media_url(name: &str, settings: &Value) -> String {
    let base = settings.get("r2_public_base_url").and_then(|v| v.as_str()).unwrap_or("");
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let raw = if base.starts_with("http") {
        format!("{}/{}", base.trim_end_matches('/'), name)
    } else {
        format!("/api/media/file?name={}", urlencoding(name))
    };
    // Cloudflare Images 免费变换：5000 次/月，超额只返回 9422 且不扣费；
    // onerror=redirect 保证失败时自动回退原图。固定一组参数避免变换次数被维度爆炸消耗。
    let transform_on = settings.get("images_transform").and_then(|v| v.as_str())
        .map(|s| s != "false").unwrap_or(true);
    if transform_on
        && base.is_empty()
        && matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "avif")
    {
        return format!("/cdn-cgi/image/format=auto,quality=82,width=1600,fit=scale-down,onerror=redirect{raw}");
    }
    raw
}

fn urlencoding(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn is_image(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "svg" | "ico" | "bmp")
}

fn session_json(row: &Value, settings: &Value) -> Value {
    let uploaded: Vec<i64> = row.get("uploaded_chunks").and_then(|v| v.as_str())
        .and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    let name = row.get("final_name").and_then(|v| v.as_str()).unwrap_or("");
    json!({
        "id": row.get("id"),
        "chunk_size": row.get("chunk_size"),
        "total_chunks": row.get("total_chunks"),
        "uploaded": uploaded,
        "done": row.get("status").and_then(|v| v.as_str()) == Some("completed"),
        "instant": false,
        "url": if name.is_empty() { String::new() } else { media_url(name, settings) },
        "storage": "r2",
        "kind": if is_image(row.get("ext").and_then(|v| v.as_str()).unwrap_or("")) { "image" } else { "file" },
        "sha256": row.get("sha256"),
        "size": row.get("total_size"),
    })
}

#[worker::send]
pub async fn upload_init(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<Value>,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let filename = p.get("filename").and_then(|v| v.as_str()).unwrap_or("");
    let ext = safe_ext(filename)?;
    let total_size = p.get("total_size").and_then(|v| v.as_i64()).unwrap_or(0);
    if total_size <= 0 || total_size > 100 * 1024 * 1024 {
        return Err(AppError::bad("文件大小需在 1B～100MB 之间"));
    }
    let sha = p.get("sha256").and_then(|v| v.as_str()).unwrap_or("").trim().to_ascii_lowercase();
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(AppError::bad("缺少有效的 SHA-256 校验值"));
    }
    let settings = settings_public(&state.db).await?;
    // 秒传去重：相同内容 + 扩展名直接复用已有 R2 对象
    let existing: Option<Value> = state.db.first(
        "SELECT filename FROM media_index WHERE sha256 = ?1 AND ext = ?2",
        &[text(&sha), text(&ext)],
    ).await.map_err(werr)?;
    if let Some(row) = existing {
        if let Some(name) = row.get("filename").and_then(|v| v.as_str()) {
            reserve(&state, 0, 0, 1).await?;
            if bucket(&state)?.get(name).execute().await.map_err(werr)?.is_some() {
                return Ok(Json(json!({
                    "id": "instant", "chunk_size": 0, "total_chunks": 0, "uploaded": [],
                    "instant": true, "url": media_url(name, &settings), "storage": "r2",
                    "kind": if is_image(&ext) { "image" } else { "file" },
                    "sha256": sha, "size": total_size,
                })));
            }
        }
    }
    let chunk_size = p.get("chunk_size").and_then(|v| v.as_i64())
        .unwrap_or(((total_size + 47) / 48).max(262_144).min(8 * 1024 * 1024))
        .clamp(262_144, 8 * 1024 * 1024);
    let total_chunks = (total_size + chunk_size - 1) / chunk_size;
    let id = Uuid::new_v4().simple().to_string();
    state.db.run(
        "INSERT INTO upload_sessions (id, filename, ext, mime, total_size, chunk_size, total_chunks, sha256, uploaded_chunks, status, created_at, updated_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'[]','active',?9,?9)",
        &[text(&id), text(filename), text(&ext), text(p.get("mime").and_then(|v| v.as_str()).unwrap_or("application/octet-stream")),
          integer(total_size), integer(chunk_size), integer(total_chunks), text(&sha), text(&now_rfc3339())],
    ).await.map_err(werr)?;
    let row: Value = state.db.first("SELECT * FROM upload_sessions WHERE id = ?1", &[text(&id)]).await.map_err(werr)?.unwrap();
    Ok(Json(session_json(&row, &settings)))
}

#[worker::send]
pub async fn upload_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let id = q.get("id").map(|s| s.as_str()).unwrap_or("");
    let row: Value = state.db.first("SELECT * FROM upload_sessions WHERE id = ?1", &[text(id)]).await.map_err(werr)?
        .ok_or_else(|| AppError::not_found("上传会话不存在"))?;
    let settings = settings_public(&state.db).await?;
    Ok(Json(session_json(&row, &settings)))
}

#[worker::send]
pub async fn upload_chunk(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    body: Body,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let id = q.get("id").map(|s| s.as_str()).unwrap_or("");
    let index = q.get("index").and_then(|v| v.parse::<i64>().ok()).unwrap_or(-1);
    let row: Value = state.db.first("SELECT * FROM upload_sessions WHERE id = ?1 AND status = 'active'", &[text(id)]).await.map_err(werr)?
        .ok_or_else(|| AppError::not_found("上传会话不存在或已结束"))?;
    let total_chunks = row.get("total_chunks").and_then(|v| v.as_i64()).unwrap_or(0);
    if index < 0 || index >= total_chunks { return Err(AppError::bad("分片序号越界")); }
    let chunk_size = row.get("chunk_size").and_then(|v| v.as_i64()).unwrap_or(0);
    let max_body = (chunk_size + 1024) as usize;
    let bytes = to_bytes(body, max_body).await.map_err(|e| AppError::bad(format!("读取分片失败: {e}")))?;
    if bytes.is_empty() || bytes.len() as i64 > chunk_size + 512 {
        return Err(AppError::bad("分片长度不正确"));
    }
    if let Some(expected) = headers.get("x-chunk-sha256").and_then(|v| v.to_str().ok()) {
        if !expected.eq_ignore_ascii_case(&hex(&bytes)) {
            return Err(AppError::bad("分片校验失败，数据可能已损坏"));
        }
    }
    let key = format!("parts/{id}/{index:05}.part");
    put_budgeted(&state, &key, bytes.to_vec(), 0).await?;
    let mut uploaded: Vec<i64> = row.get("uploaded_chunks").and_then(|v| v.as_str())
        .and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    if !uploaded.contains(&index) {
        uploaded.push(index);
        uploaded.sort_unstable();
    }
    state.db.run(
        "UPDATE upload_sessions SET uploaded_chunks = ?1, updated_at = ?2 WHERE id = ?3",
        &[text(&serde_json::to_string(&uploaded).unwrap_or_else(|_| "[]".into())), text(&now_rfc3339()), text(id)],
    ).await.map_err(werr)?;
    Ok(Json(json!({ "ok": true, "index": index, "uploaded": uploaded.len(), "total_chunks": total_chunks })))
}

#[worker::send]
pub async fn upload_complete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let id = q.get("id").map(|s| s.as_str()).unwrap_or("");
    let row: Value = state.db.first("SELECT * FROM upload_sessions WHERE id = ?1", &[text(id)]).await.map_err(werr)?
        .ok_or_else(|| AppError::not_found("上传会话不存在"))?;
    let settings = settings_public(&state.db).await?;
    if row.get("status").and_then(|v| v.as_str()) == Some("completed") {
        let name = row.get("final_name").and_then(|v| v.as_str()).unwrap_or("");
        return Ok(Json(json!({
            "ok": true, "url": media_url(name, &settings), "storage": "r2",
            "kind": if is_image(row.get("ext").and_then(|v| v.as_str()).unwrap_or("")) { "image" } else { "file" },
            "sha256": row.get("sha256"), "size": row.get("total_size"),
        })));
    }
    let total_chunks = row.get("total_chunks").and_then(|v| v.as_i64()).unwrap_or(0);
    let ext = row.get("ext").and_then(|v| v.as_str()).unwrap_or("");
    let expected_sha = row.get("sha256").and_then(|v| v.as_str()).unwrap_or("");
    let mut merged = Vec::new();
    let mut parts = Vec::new();
    reserve(&state, 0, 0, total_chunks).await?;
    for i in 0..total_chunks {
        let key = format!("parts/{id}/{i:05}.part");
        let obj = bucket(&state)?.get(&key).execute().await.map_err(werr)?
            .ok_or_else(|| AppError::bad(format!("缺少第 {} 个分片，请续传", i + 1)))?;
        let bytes = obj.body().ok_or_else(|| AppError::internal("分片内容为空"))?.bytes().await.map_err(werr)?;
        merged.extend_from_slice(&bytes);
        parts.push((key, obj.version(), obj.size() as i64));
    }
    let total_size = row.get("total_size").and_then(|v| v.as_i64()).unwrap_or(0);
    if merged.len() as i64 != total_size || !hex(&merged).eq_ignore_ascii_case(expected_sha) {
        return Err(AppError::bad("全文件 SHA-256 校验失败，请重新上传分片或取消上传"));
    }
    let final_name = format!("{}.{}", Uuid::new_v4().simple(), ext);
    put_budgeted(&state, &final_name, merged, 0).await?;
    state.db.run(
        "INSERT OR REPLACE INTO media_index (sha256, ext, filename) VALUES (?1,?2,?3)",
        &[text(expected_sha), text(ext), text(&final_name)],
    ).await.map_err(werr)?;
    state.db.run(
        "UPDATE upload_sessions SET status = 'completed', final_name = ?1, updated_at = ?2 WHERE id = ?3",
        &[text(&final_name), text(&now_rfc3339()), text(id)],
    ).await.map_err(werr)?;
    // 最终对象和会话均已持久化后才清理分片，避免失败时破坏断点续传。
    // 每个分片删除都是一次 R2 A 类操作，按实际分片数一次性预留（失败即停，分片保留待续传/对账）。
    if !parts.is_empty() {
        reserve(&state, 0, parts.len() as i64, 0).await?;
    }
    for (key, version, size) in parts {
        if bucket(&state)?.delete(&key).await.is_ok() {
            release(&state, &version, size).await?;
        }
    }
    Ok(Json(json!({
        "ok": true, "url": media_url(&final_name, &settings), "storage": "r2",
        "kind": if is_image(ext) { "image" } else { "file" },
        "sha256": expected_sha, "size": total_size,
    })))
}

#[worker::send]
pub async fn upload_abort(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let id = q.get("id").map(|s| s.as_str()).unwrap_or("");
    if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        let prefix = format!("parts/{id}/");
        reserve(&state, 0, 1, 0).await?;
        let objects = bucket(&state)?.list().prefix(&prefix).execute().await.map_err(werr)?;
        let list = objects.objects();
        if !list.is_empty() {
            reserve(&state, 0, list.len() as i64, 0).await?;
        }
        for obj in list {
            bucket(&state)?.delete(&obj.key()).await.map_err(werr)?;
            release(&state, &obj.version(), obj.size() as i64).await?;
        }
        state.db.run("DELETE FROM upload_sessions WHERE id = ?1", &[text(id)]).await.map_err(werr)?;
    }
    Ok(Json(json!({ "ok": true })))
}

/// 小文件单次 multipart 上传（<512 KiB 更省请求）
#[worker::send]
pub async fn upload_image(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let settings = settings_public(&state.db).await?;
    while let Some(field) = multipart.next_field().await.map_err(|e| AppError::bad(e.to_string()))? {
        let name = field.file_name().unwrap_or("upload.bin").to_string();
        let ext = safe_ext(&name)?;
        let bytes = field.bytes().await.map_err(|e| AppError::bad(e.to_string()))?;
        if bytes.is_empty() { return Err(AppError::bad("不支持空文件")); }
        if bytes.len() > 512 * 1024 {
            return Err(AppError::bad("超过 512 KiB 请使用分片上传"));
        }
        let sha = hex(&bytes);
        let existing: Option<Value> = state.db.first(
            "SELECT filename FROM media_index WHERE sha256 = ?1 AND ext = ?2",
            &[text(&sha), text(&ext)],
        ).await.map_err(werr)?;
        let final_name = if let Some(row) = existing {
            row.get("filename").and_then(|v| v.as_str()).unwrap_or("").to_string()
        } else {
            String::new()
        };
        if !final_name.is_empty() { reserve(&state, 0, 0, 1).await?; }
        let final_name = if !final_name.is_empty() && bucket(&state)?.get(&final_name).execute().await.map_err(werr)?.is_some() {
            final_name
        } else {
            let n = format!("{}.{}", Uuid::new_v4().simple(), ext);
            put_budgeted(&state, &n, bytes.to_vec(), 0).await?;
            state.db.run(
                "INSERT OR REPLACE INTO media_index (sha256, ext, filename) VALUES (?1,?2,?3)",
                &[text(&sha), text(&ext), text(&n)],
            ).await.map_err(werr)?;
            n
        };
        return Ok(Json(json!({ "url": media_url(&final_name, &settings), "storage": "r2" })));
    }
    Err(AppError::bad("未收到上传文件"))
}

#[worker::send]
pub async fn list_media(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Vec<Value>>> {
    let _ = require_admin(&state, &headers).await?;
    let settings = settings_public(&state.db).await?;
    reserve(&state, 0, 1, 0).await?;
    let objects = bucket(&state)?.list().execute().await.map_err(werr)?;
    let mut items = Vec::new();
    for obj in objects.objects() {
        let name = obj.key();
        if name.starts_with("parts/") || name.starts_with('_') { continue; }
        let size = obj.size();
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        items.push(json!({
            "name": name,
            "url": media_url(&name, &settings),
            "kind": if is_image(&ext) { "image" } else { "file" },
            "size": size,
            "modified": now_rfc3339(),
            "storage": "r2",
        }));
    }
    items.sort_by(|a, b| b["modified"].as_str().cmp(&a["modified"].as_str()));
    Ok(Json(items))
}

#[worker::send]
pub async fn delete_media(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let name = safe_key(q.get("name").map(|s| s.as_str()).unwrap_or(""))?;
    reserve(&state, 0, 1, 1).await?; // 1 次 delete(A) + 1 次 get(B)
    let old = bucket(&state)?.get(&name).execute().await.map_err(werr)?;
    bucket(&state)?.delete(&name).await.map_err(werr)?;
    if let Some(obj) = old { release(&state, &obj.version(), obj.size() as i64).await?; }
    state.db.run("DELETE FROM media_index WHERE filename = ?1", &[text(&name)]).await.map_err(werr)?;
    Ok(Json(json!({ "ok": true, "name": name })))
}

#[worker::send]
pub async fn download_media(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let name = safe_key(q.get("name").map(|s| s.as_str()).unwrap_or(""))?;
    reserve(&state, 0, 0, 1).await?;
    let obj = bucket(&state)?.get(&name).execute().await.map_err(werr)?
        .ok_or_else(|| AppError::not_found("文件不存在"))?;
    let mime = mime_from_ext(name.rsplit('.').next().unwrap_or(""));
    let size = obj.size();
    let resp = axum::http::Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
        .header(header::ETAG, format!("\"{:x}\"", obj.size() ^ obj.key().len() as u64));

    if let Some(range) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        if let Some(rest) = range.strip_prefix("bytes=") {
            let mut parts = rest.splitn(2, '-');
            let start = parts.next().and_then(|v| v.parse::<u64>().ok());
            let end = parts.next().and_then(|v| v.parse::<u64>().ok());
            let (s, e) = match (start, end) {
                (Some(s), Some(e)) if s <= e && s < size => (s, e.min(size - 1)),
                (Some(s), None) if s < size => (s, size - 1),
                (None, Some(suffix)) if suffix > 0 => (size.saturating_sub(suffix).max(0), size - 1),
                _ => {
                    return Ok((StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{size}"))]).into_response());
                }
            };
            reserve(&state, 0, 0, 1).await?;
            let partial = bucket(&state)?.get(&name).range(worker::Range::OffsetWithLength { offset: s, length: e - s + 1 }).execute().await.map_err(werr)?
                .ok_or_else(|| AppError::not_found("文件不存在"))?;
            let bytes = partial.body().ok_or_else(|| AppError::internal("文件内容为空"))?.bytes().await.map_err(werr)?;
            return Ok(resp
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_RANGE, format!("bytes {s}-{e}/{size}"))
                .header(header::CONTENT_LENGTH, bytes.len().to_string())
                .body(Body::from(bytes))?);
        }
    }
    let bytes = obj.body().ok_or_else(|| AppError::internal("文件内容为空"))?.bytes().await.map_err(werr)?;
    Ok(resp.header(header::CONTENT_LENGTH, bytes.len().to_string())
        .body(Body::from(bytes))?)
}

fn mime_from_ext(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif",
        "webp" => "image/webp", "avif" => "image/avif", "svg" => "image/svg+xml",
        "mp4" => "video/mp4", "webm" => "video/webm", "mp3" => "audio/mpeg",
        "pdf" => "application/pdf", "zip" => "application/zip", "json" => "application/json",
        "txt" | "md" => "text/plain; charset=utf-8", "css" => "text/css", "js" => "text/javascript",
        _ => "application/octet-stream",
    }
}

#[worker::send]
pub async fn storage_status(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    Ok(Json(json!({ "storage_type": "r2", "bucket": "msxt-media" })))
}

/// 免费额度实时看板：展示存储/A类/B类用量、预警与硬拒存阈值
#[worker::send]
pub async fn admin_quota(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    Ok(Json(quota_status(&state).await?))
}

#[worker::send]
pub async fn get_storage(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let settings = settings_public(&state.db).await?;
    Ok(Json(json!({
        "storage_type": "r2",
        "r2_endpoint": settings.get("r2_endpoint").and_then(|v| v.as_str()).unwrap_or(""),
        "r2_region": "auto",
        "r2_bucket": "msxt-media",
        "r2_access_key_id": "worker-binding",
        "r2_secret_key_set": false,
        "r2_public_base_url": settings.get("r2_public_base_url").and_then(|v| v.as_str()).unwrap_or(""),
    })))
}

#[worker::send]
pub async fn update_storage(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<Value>,
) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    if let Some(url) = p.get("r2_public_base_url").and_then(|v| v.as_str()) {
        let url = url.trim();
        if !url.is_empty() && !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(AppError::bad("R2 公共地址需以 http(s):// 开头"));
        }
        state.db.run(
            "INSERT INTO settings (key, value) VALUES ('r2_public_base_url', ?1) ON CONFLICT(key) DO UPDATE SET value = ?1",
            &[text(url)],
        ).await.map_err(werr)?;
    }
    get_storage(axum::extract::State(state), headers).await
}

#[worker::send]
pub async fn test_storage(State(state): State<AppState>, headers: HeaderMap, Json(_p): Json<Value>) -> ApiResult<Json<Value>> {
    let _ = require_admin(&state, &headers).await?;
    let key = format!("_probe_{}.txt", Uuid::new_v4().simple());
    let probe = put_budgeted(&state, &key, b"ok".to_vec(), 1).await?;
    let read = match bucket(&state)?.get(&key).execute().await.map_err(werr)? {
        Some(o) => match o.body() {
            Some(b) => b.text().await.map_err(werr)?,
            None => String::new(),
        },
        None => String::new(),
    };
    reserve(&state, 0, 1, 0).await?; // 探测文件 delete(A)
    bucket(&state)?.delete(&key).await.map_err(werr)?;
    release(&state, &probe.version(), 2).await?;
    if read == "ok" {
        return Ok(Json(json!({ "ok": true, "url": "r2://msxt-media" })));
    }
    Err(AppError::internal("R2 连通性测试失败"))
}
