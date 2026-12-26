//! 高效安全的文件传输：分片上传 + 断点续传 + 并行校验 + 秒传去重 + HTTP Range 流式下载。
//!
//! 设计要点（全部 Safe Rust）：
//! - 上传会话元数据落 SQLite（预编译参数化 SQL），分片落 `uploads/.parts/{id}/`；
//! - 动态块大小：客户端自适应，服务端钳制 256KiB～8MiB，且单文件请求数 ≤ 48（兼顾限流与吞吐）；
//! - 校验链：扩展名白名单 + 单片长度校验 + 可选单片 SHA-256 + 合成时全文件流式 SHA-256 比对，
//!   不丢包、不落盘损坏文件；内容寻址索引（media_index）实现秒传去重；
//! - 下载：按 Range 从磁盘流式读取（单次内存 ≤ 8MiB 缓冲，实际为流式分块），
//!   支持 206/416/304/ETag/immutable 缓存；R2 模式直接 302 到 CDN/R2 公共地址，由边缘节点承担 Range 与带宽。

use crate::{
    auth::AdminAuth,
    error::{AppError, Result},
    handlers::media::{allowed_upload, is_image, safe_filename},
    models::{now_rfc3339, UploadInitPayload},
    r2_storage::{load_r2_config, public_url, put_object, storage_type},
    state::AppState,
};
use axum::{
    body::{to_bytes, Body},
    extract::{Query, State},
    http::{
        header::{self, HeaderMap, HeaderValue},
        StatusCode,
    },
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use rusqlite::params;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::PathBuf,
};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, SeekFrom},
};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

const MIN_CHUNK: u64 = 256 * 1024;
const MAX_CHUNK: u64 = 8 * 1024 * 1024;
const MAX_CHUNKS: u64 = 48;
const SESSION_TTL_HOURS: i64 = 24;

#[derive(Debug, Clone)]
struct UploadSession {
    id: String,
    ext: String,
    mime: String,
    total_size: u64,
    chunk_size: u64,
    total_chunks: u64,
    sha256: String,
    uploaded_chunks: Vec<u64>,
}

fn parts_root() -> PathBuf {
    PathBuf::from("uploads").join(".parts")
}

fn session_dir(id: &str) -> Result<PathBuf> {
    if !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        Ok(parts_root().join(id))
    } else {
        Err(AppError::BadRequest("上传会话标识不合法".into()))
    }
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn load_session(conn: &rusqlite::Connection, id: &str) -> Result<UploadSession> {
    let row = conn
        .query_row(
            "SELECT id, ext, mime, total_size, chunk_size, total_chunks, sha256, uploaded_chunks \
             FROM upload_sessions WHERE id = ?1 AND status = 'active'",
            params![id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, u64>(3)?,
                    r.get::<_, u64>(4)?,
                    r.get::<_, u64>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                ))
            },
        )
        .map_err(|_| AppError::NotFound("上传会话不存在或已过期，请重新上传".into()))?;
    let uploaded: Vec<u64> = serde_json::from_str(&row.7).unwrap_or_default();
    Ok(UploadSession {
        id: row.0,
        ext: row.1,
        mime: row.2,
        total_size: row.3,
        chunk_size: row.4,
        total_chunks: row.5,
        sha256: row.6,
        uploaded_chunks: uploaded,
    })
}

fn cleanup_expired(conn: &rusqlite::Connection) -> Result<()> {
    let cutoff = (Utc::now() - chrono::Duration::hours(SESSION_TTL_HOURS)).to_rfc3339();
    let ids: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT id FROM upload_sessions WHERE updated_at < ?1 OR status != 'active'",
        )?;
        let rows = stmt.query_map(params![cutoff], |r| r.get(0))?;
        let mut out = Vec::new();
        for r in rows { out.push(r?); }
        out
    };
    for id in ids {
        let _ = conn.execute(
            "DELETE FROM upload_sessions WHERE id = ?1",
            params![id],
        );
        if let Ok(dir) = session_dir(&id) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct UploadInitView {
    pub id: String,
    pub chunk_size: u64,
    pub total_chunks: u64,
    pub uploaded: Vec<u64>,
    pub instant: bool,
    pub url: String,
    pub storage: String,
    pub kind: String,
    pub sha256: String,
    pub size: u64,
}

/// 初始化分片上传；命中同一 SHA-256 索引时直接秒传（0 分片请求）
pub async fn init_upload(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Json(payload): Json<UploadInitPayload>,
) -> Result<Json<UploadInitView>> {
    // 空 MIME 强制按扩展名白名单校验，防止伪造 Content-Type 绕过
    let (_ext, canonical_mime, max_bytes) = allowed_upload(&payload.filename, "")
        .ok_or_else(|| AppError::BadRequest("不支持的文件格式".into()))?;
    let ext = _ext.to_string();
    if payload.total_size == 0 || payload.total_size > max_bytes {
        return Err(AppError::BadRequest(format!(
            "文件大小需在 1B～{}MB 之间",
            max_bytes / 1024 / 1024
        )));
    }
    if !is_sha256_hex(&payload.sha256) {
        return Err(AppError::BadRequest("文件校验值格式不正确".into()));
    }
    let ip_key = "upload:init";
    if let Err(secs) = state.security.limiter.check(ip_key, 120, 600) {
        return Err(AppError::rate_limited(secs));
    }

    let mode = state.with_conn(|conn| {
        cleanup_expired(conn)?;
        let existing: Option<String> = conn.query_row(
            "SELECT filename FROM media_index WHERE sha256 = ?1 AND ext = ?2",
            params![payload.sha256, ext],
            |r| r.get(0),
        ).ok();
        Ok((storage_type(conn), existing))
    })?;
    if let Some(filename) = mode.1 {
        let url = if mode.0 == "r2" {
            let cfg = state.with_conn(load_r2_config)?;
            let fallback = url::Url::parse("https://r2.cloudflarestorage.com").unwrap();
            public_url(&cfg, &format!("images/{filename}"), &fallback)
        } else {
            let path = PathBuf::from("uploads").join(&filename);
            if path.is_file() {
                format!("/api/media/file?name={}", urlencoding(&filename))
            } else {
                String::new()
            }
        };
        if !url.is_empty() {
            return Ok(Json(UploadInitView {
                id: String::new(),
                chunk_size: MAX_CHUNK,
                total_chunks: 0,
                uploaded: Vec::new(),
                instant: true,
                url,
                storage: mode.0,
                kind: if is_image(&filename) { "image" } else { "file" }.into(),
                sha256: payload.sha256,
                size: payload.total_size,
            }));
        }
    }

    // 动态块大小：优先客户端建议，同时保证单文件分片请求 ≤ 48 次
    let min_by_count = payload.total_size.div_ceil(MAX_CHUNKS);
    let chunk_size = payload
        .chunk_size
        .unwrap_or(2 * 1024 * 1024)
        .max(MIN_CHUNK)
        .max(min_by_count)
        .min(MAX_CHUNK);
    let total_chunks = payload.total_size.div_ceil(chunk_size);
    if total_chunks > MAX_CHUNKS {
        return Err(AppError::BadRequest("文件过大或分片过小".into()));
    }
    let id = Uuid::new_v4().simple().to_string();
    let now = now_rfc3339();
    fs::create_dir_all(session_dir(&id)?).await?;
    state.with_conn(|conn| {
        conn.execute(
            "INSERT INTO upload_sessions (id, filename, ext, mime, total_size, chunk_size, total_chunks, sha256, uploaded_chunks, status, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '[]', 'active', ?9, ?9)",
            params![
                id,
                payload.filename,
                ext,
                canonical_mime,
                payload.total_size,
                chunk_size,
                total_chunks,
                payload.sha256,
                now,
            ],
        )?;
        Ok(())
    })?;
    Ok(Json(UploadInitView {
        id,
        chunk_size,
        total_chunks,
        uploaded: Vec::new(),
        instant: false,
        url: String::new(),
        storage: mode.0,
        kind: if is_image(&ext) { "image" } else { "file" }.into(),
        sha256: payload.sha256,
        size: payload.total_size,
    }))
}

/// 查询已上传分片，用于断点续传
pub async fn upload_status(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Query(params_map): Query<HashMap<String, String>>,
) -> Result<Json<serde_json::Value>> {
    let id = params_map.get("id").map(|s| s.as_str()).unwrap_or("");
    let session = state.with_conn(|conn| load_session(conn, id))?;
    let uploaded: Vec<u64> = session
        .uploaded_chunks
        .into_iter()
        .filter(|i| session_dir(&session.id).map(|d| d.join(format!("{i:05}.part")).is_file()).unwrap_or(false))
        .collect();
    Ok(Json(json!({
        "id": session.id,
        "chunk_size": session.chunk_size,
        "total_chunks": session.total_chunks,
        "uploaded": uploaded,
        "done": uploaded.len() as u64 == session.total_chunks,
    })))
}

/// 上传单片；支持 x-chunk-sha256 头做逐片完整性校验
pub async fn upload_chunk(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Query(params_map): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<serde_json::Value>> {
    let id = params_map.get("id").map(|s| s.as_str()).unwrap_or("");
    let index: u64 = params_map
        .get("index")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| AppError::BadRequest("分片序号不合法".into()))?;
    let session = state.with_conn(|conn| load_session(conn, id))?;
    if index >= session.total_chunks {
        return Err(AppError::BadRequest("分片序号越界".into()));
    }
    let expected_len = session
        .chunk_size
        .min(session.total_size - index * session.chunk_size);
    let data = to_bytes(body, (session.chunk_size + 1024) as usize)
        .await
        .map_err(|_| AppError::BadRequest("分片过大或读取失败".into()))?;
    if data.len() as u64 != expected_len {
        return Err(AppError::BadRequest("分片长度与会话不一致".into()));
    }
    if let Some(want) = headers.get("x-chunk-sha256").and_then(|v| v.to_str().ok()) {
        if !is_sha256_hex(want) {
            return Err(AppError::BadRequest("分片校验值格式不正确".into()));
        }
        let got = hex::encode(Sha256::digest(&data));
        if got != want {
            return Err(AppError::BadRequest("分片校验失败，请重传该分片".into()));
        }
    }
    let dir = session_dir(&session.id)?;
    fs::create_dir_all(&dir).await?;
    let part = dir.join(format!("{index:05}.part"));
    let tmp = dir.join(format!("{index:05}.part.tmp"));
    let mut f = fs::File::create(&tmp).await?;
    f.write_all(&data).await?;
    f.flush().await?;
    drop(f);
    fs::rename(&tmp, &part).await?;

    let uploaded = state.with_conn(|conn| {
        // 在单次持锁内读改写，天然避免并行分片覆盖彼此的已上传列表
        let current = load_session(conn, &session.id)?;
        let mut list = current.uploaded_chunks;
        if !list.contains(&index) {
            list.push(index);
            list.sort_unstable();
            let encoded = serde_json::to_string(&list)?;
            conn.execute(
                "UPDATE upload_sessions SET uploaded_chunks = ?1, updated_at = ?2 WHERE id = ?3",
                params![encoded, now_rfc3339(), session.id],
            )?;
        }
        Ok(list)
    })?;
    Ok(Json(json!({
        "ok": true,
        "index": index,
        "uploaded": uploaded.len(),
        "total_chunks": session.total_chunks,
    })))
}

/// 合并分片并校验全文件 SHA-256；校验失败绝不发布文件
pub async fn complete_upload(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Query(params_map): Query<HashMap<String, String>>,
) -> Result<Json<serde_json::Value>> {
    let id = params_map.get("id").map(|s| s.as_str()).unwrap_or("");
    let session = state.with_conn(|conn| load_session(conn, id))?;
    let dir = session_dir(&session.id)?;
    let missing: Vec<u64> = (0..session.total_chunks)
        .filter(|i| !session.uploaded_chunks.contains(i) || !dir.join(format!("{i:05}.part")).is_file())
        .collect();
    if !missing.is_empty() {
        return Err(AppError::BadRequest(format!(
            "还有 {} 个分片未上传，请续传后再合并",
            missing.len()
        )));
    }

    let filename = format!("{}.{}", Uuid::new_v4().simple(), session.ext);
    let final_path = PathBuf::from("uploads").join(&filename);
    let mut hasher = Sha256::new();
    let mut out = fs::File::create(&final_path).await?;
    for i in 0..session.total_chunks {
        let part_path = dir.join(format!("{i:05}.part"));
        let bytes = fs::read(&part_path).await?;
        hasher.update(&bytes);
        out.write_all(&bytes).await?;
    }
    out.flush().await?;
    drop(out);
    let digest = hex::encode(hasher.finalize());
    if digest != session.sha256 {
        let _ = fs::remove_file(&final_path).await;
        return Err(AppError::BadRequest("文件完整性校验失败，已丢弃损坏文件，请重新上传".into()));
    }

    let cfg = state.with_conn(|conn| {
        let mode = storage_type(conn);
        Ok(if mode == "r2" { Some(load_r2_config(conn)?) } else { None })
    })?;
    let storage = if let Some(cfg) = cfg {
        if cfg.is_complete() {
            let data = fs::read(&final_path).await?;
            let _url = put_object(&cfg, &format!("images/{filename}"), &data, &session.mime).await?;
            let _ = fs::remove_file(&final_path).await;
            "r2"
        } else {
            "local"
        }
    } else {
        "local"
    };
    let url = if storage == "r2" {
        let cfg = state.with_conn(load_r2_config)?;
        let fallback = url::Url::parse("https://r2.cloudflarestorage.com").unwrap();
        public_url(&cfg, &format!("images/{filename}"), &fallback)
    } else {
        format!("/api/media/file?name={}", urlencoding(&filename))
    };

    state.with_conn(|conn| {
        conn.execute(
            "INSERT INTO media_index (sha256, ext, filename) VALUES (?1, ?2, ?3) \
             ON CONFLICT(sha256, ext) DO UPDATE SET filename = excluded.filename",
            params![digest, session.ext, filename],
        )?;
        conn.execute(
            "UPDATE upload_sessions SET status = 'done', final_name = ?1, updated_at = ?2 WHERE id = ?3",
            params![filename, now_rfc3339(), session.id],
        )?;
        Ok(())
    })?;
    let _ = fs::remove_dir_all(&dir).await;

    Ok(Json(json!({
        "ok": true,
        "url": url,
        "storage": storage,
        "kind": if is_image(&filename) { "image" } else { "file" },
        "sha256": digest,
        "size": session.total_size,
        "filename": filename,
    })))
}

/// 主动取消上传，立即释放临时分片
pub async fn abort_upload(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Query(params_map): Query<HashMap<String, String>>,
) -> Result<Json<serde_json::Value>> {
    let id = params_map.get("id").map(|s| s.as_str()).unwrap_or("");
    state.with_conn(|conn| {
        conn.execute(
            "UPDATE upload_sessions SET status = 'aborted', updated_at = ?1 WHERE id = ?2",
            params![now_rfc3339(), id],
        )?;
        Ok(())
    })?;
    let _ = fs::remove_dir_all(session_dir(id)?).await;
    Ok(Json(json!({ "ok": true })))
}

fn urlencoding(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 解析 Range 头；返回 (start, end_inclusive) 或 None 表示全量
fn parse_range(header: &str, size: u64) -> Option<(u64, u64)> {
    let rest = header.trim().strip_prefix("bytes=")?;
    let spec = rest.split(',').next()?.trim();
    let (start_s, end_s) = spec.split_once('-')?;
    if start_s.is_empty() {
        // 后缀范围：bytes=-500
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 || size == 0 { return None; }
        return Some((size.saturating_sub(suffix), size - 1));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= size { return None; }
    let end = if end_s.is_empty() {
        size - 1
    } else {
        end_s.parse::<u64>().ok()?.min(size - 1)
    };
    if end < start { return None; }
    Some((start, end))
}

/// 公开文件下载/预览：Range 206、ETag 304、immutable 缓存，R2 模式 302 直达边缘
pub async fn download_media(
    State(state): State<AppState>,
    Query(params_map): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Result<Response> {
    let name = safe_filename(params_map.get("name").map(|s| s.as_str()).unwrap_or(""))?;
    // 只服务白名单格式，杜绝 .db / .env / 临时分片被读取
    let (_, canonical_mime, _) = allowed_upload(&name, "")
        .ok_or_else(|| AppError::NotFound("文件不存在".into()))?;
    let mode = state.with_conn(|conn| Ok(storage_type(conn)))?;
    if mode == "r2" {
        let cfg = state.with_conn(load_r2_config)?;
        if cfg.is_complete() {
            let fallback = url::Url::parse("https://r2.cloudflarestorage.com").unwrap();
            let target = public_url(&cfg, &format!("images/{name}"), &fallback);
            let loc = HeaderValue::from_str(&target)
                .map_err(|_| AppError::Internal("文件地址无效".into()))?;
            return Ok((StatusCode::FOUND, [(header::LOCATION, loc)]).into_response());
        }
    }
    let root = fs::canonicalize("uploads").await.unwrap_or_else(|_| PathBuf::from("uploads"));
    let path = PathBuf::from("uploads").join(&name);
    if !path.is_file() {
        return Err(AppError::NotFound("文件不存在".into()));
    }
    let canonical = fs::canonicalize(&path).await?;
    if canonical.parent() != Some(root.as_path()) {
        return Err(AppError::Forbidden("非法文件路径".into()));
    }
    let meta = fs::metadata(&path).await?;
    let size = meta.len();
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| DateTime::<Utc>::from(t).timestamp().try_into().ok())
        .unwrap_or(0u64);
    let etag = format!("\"{size:x}-{modified:x}\"");
    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim() == etag || v.contains(&etag))
        .unwrap_or(false)
    {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }

    let range_header = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let range = range_header.and_then(|v| parse_range(v, size));
    // 语法为 bytes=... 但起始位置越界：按 RFC 7233 返回 416，而不是退化为 200 全量
    if range_header.map(|v| v.trim().starts_with("bytes=")).unwrap_or(false) && range.is_none() {
        let mut err = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
        if let Ok(v) = HeaderValue::from_str(&format!("bytes */{size}")) {
            err.headers_mut().insert(header::CONTENT_RANGE, v);
        }
        return Ok(err);
    }
    let (status, start, length) = match range {
        Some((s, e)) => (StatusCode::PARTIAL_CONTENT, s, e - s + 1),
        None => (StatusCode::OK, 0, size),
    };

    let mut resp = Response::new(Body::empty());
    *resp.status_mut() = status;
    let h = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(canonical_mime) {
        h.insert(header::CONTENT_TYPE, v);
    }
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(v) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, v);
    }
    // 文件名不可复用（UUID / 内容哈希），允许浏览器与 CDN 长期不可变缓存
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    let is_download = params_map.get("download").map(|s| s == "1").unwrap_or(false);
    let ascii_name: String = name.chars().filter(|c| c.is_ascii() && !c.is_control()).collect();
    let disposition = if is_download {
        format!("attachment; filename=\"{}\"; filename*=UTF-8''{}", ascii_name, urlencoding(&name))
    } else {
        "inline".into()
    };
    if let Ok(v) = HeaderValue::from_str(&disposition) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    if let Some((s, e)) = range {
        if let Ok(v) = HeaderValue::from_str(&format!("bytes {s}-{e}/{size}")) {
            h.insert(header::CONTENT_RANGE, v);
        }
    }
    if let Ok(v) = HeaderValue::from_str(&length.to_string()) {
        h.insert(header::CONTENT_LENGTH, v);
    }
    if length > 0 {
        let mut file = fs::File::open(&canonical).await?;
        file.seek(SeekFrom::Start(start)).await?;
        let reader = file.take(length);
        *resp.body_mut() = Body::from_stream(ReaderStream::new(reader));
    }
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_parsing_covers_suffix_open_and_invalid() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_range("bytes=-128", 1000), Some((872, 999)));
        assert_eq!(parse_range("bytes=0-9999", 1000), Some((0, 999)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("bytes=20-10", 1000), None);
        assert_eq!(parse_range("items=0-9", 1000), None);
    }

    #[test]
    fn dynamic_chunk_size_bounds_requests_and_keeps_efficient_size() {
        for size in [1u64, 1024, 512 * 1024, 5 * 1024 * 1024, 80 * 1024 * 1024] {
            let min_by_count = size.div_ceil(MAX_CHUNKS);
            let chunk = (2 * 1024 * 1024u64).max(MIN_CHUNK).max(min_by_count).min(MAX_CHUNK);
            let chunks = size.div_ceil(chunk);
            assert!(chunks <= MAX_CHUNKS);
            assert!(chunk >= MIN_CHUNK && chunk <= MAX_CHUNK);
        }
    }

    #[test]
    fn sha256_validation_rejects_short_or_non_hex() {
        assert!(is_sha256_hex(&"a".repeat(64)));
        assert!(!is_sha256_hex(&"a".repeat(63)));
        assert!(!is_sha256_hex(&format!("{}z", "a".repeat(63))));
    }
}
