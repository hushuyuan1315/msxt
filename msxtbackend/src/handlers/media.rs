use crate::{
    auth::AdminAuth,
    error::{AppError, Result},
    r2_storage::{delete_object, list_objects, load_r2_config, public_url, storage_type},
    state::AppState,
};
use axum::{extract::State, Json};
use chrono::{DateTime, Local};
use serde::Serialize;
use serde_json::json;
use std::path::Path;

#[derive(Debug, Serialize)]
pub struct MediaItem {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub modified: String,
    pub storage: String,
    /// image | file（视频、音频、文档、压缩包等附件）
    pub kind: String,
}

/// 白名单：图片与常用附件（MP4 / PDF / ZIP / DOCX / XLSX / PPTX 等），返回 (扩展名, 规范 MIME)
pub(crate) fn allowed_upload(file_name: &str, mime: &str) -> Option<(&'static str, &'static str, u64)> {
    let ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let by_mime: &[(&str, &str, &str, u64)] = &[
        ("image/png", "png", "image/png", 10),
        ("image/jpeg", "jpg", "image/jpeg", 10),
        ("image/gif", "gif", "image/gif", 10),
        ("image/webp", "webp", "image/webp", 10),
        ("image/avif", "avif", "image/avif", 10),
        ("image/svg+xml", "svg", "image/svg+xml", 5),
        ("video/mp4", "mp4", "video/mp4", 100),
        ("video/webm", "webm", "video/webm", 100),
        ("audio/mpeg", "mp3", "audio/mpeg", 30),
        ("audio/wav", "wav", "audio/wav", 30),
        ("application/pdf", "pdf", "application/pdf", 50),
        ("application/zip", "zip", "application/zip", 100),
        ("application/x-zip-compressed", "zip", "application/zip", 100),
        ("application/msword", "doc", "application/msword", 50),
        ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document", 50),
        ("application/vnd.ms-excel", "xls", "application/vnd.ms-excel", 50),
        ("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", 50),
        ("application/vnd.ms-powerpoint", "ppt", "application/vnd.ms-powerpoint", 50),
        ("application/vnd.openxmlformats-officedocument.presentationml.presentation", "pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation", 50),
        ("text/plain", "txt", "text/plain; charset=utf-8", 10),
        ("text/markdown", "md", "text/markdown; charset=utf-8", 10),
        ("application/json", "json", "application/json", 10),
        ("text/csv", "csv", "text/csv; charset=utf-8", 20),
    ];
    let clean_mime = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    for (m, e, canonical, mb) in by_mime {
        if clean_mime == *m || ext == *e {
            return Some((e, canonical, mb * 1024 * 1024));
        }
    }
    None
}

pub(crate) fn is_image(name: &str) -> bool {
    matches!(
        Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "avif")
    )
}

fn media_kind(name: &str) -> &'static str {
    if is_image(name) { "image" } else { "file" }
}

pub(crate) fn safe_filename(name: &str) -> Result<String> {
    let name = name.trim().trim_start_matches('/');
    if name.is_empty()
        || name.len() > 180
        || name.contains("..")
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return Err(AppError::BadRequest("文件名不合法".into()));
    }
    Ok(name.to_string())
}

/// 媒体库列表：本地 uploads 目录或 Cloudflare R2 images/ 前缀
pub async fn list_media(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
) -> Result<Json<Vec<MediaItem>>> {
    let (mode, cfg) = state.with_conn(|conn| {
        let mode = storage_type(conn);
        let cfg = if mode == "r2" { Some(load_r2_config(conn)?) } else { None };
        Ok((mode, cfg))
    })?;

    if mode == "r2" {
        let cfg = cfg.ok_or_else(|| AppError::BadRequest("R2 配置不可用".into()))?;
        let objects = list_objects(&cfg, "images/").await?;
        let fallback = url::Url::parse("https://r2.cloudflarestorage.com").unwrap();
        let items = objects
            .into_iter()
            .map(|(key, size)| {
                let name = key.trim_start_matches("images/").to_string();
                MediaItem {
                    url: public_url(&cfg, &key, &fallback),
                    kind: media_kind(&name).into(),
                    name,
                    size,
                    modified: String::new(),
                    storage: "r2".into(),
                }
            })
            .collect();
        return Ok(Json(items));
    }

    let mut items = Vec::new();
    let mut entries = tokio::fs::read_dir("uploads")
        .await
        .map_err(|e| AppError::Internal(format!("读取上传目录失败: {e}")))?;
    while let Some(entry) = entries
        .next_entry()
        .await
        .map_err(|e| AppError::Internal(format!("读取文件失败: {e}")))?
    {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = match entry.file_name().into_string() {
            Ok(name) => name,
            Err(_) => continue,
        };
        let meta = entry
            .metadata()
            .await
            .map_err(|e| AppError::Internal(format!("读取文件信息失败: {e}")))?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| DateTime::<Local>::from(t).format("%Y-%m-%d %H:%M").to_string().into())
            .unwrap_or_default();
        items.push(MediaItem {
            url: format!("/uploads/{name}"),
            kind: media_kind(&name).into(),
            name,
            size: meta.len(),
            modified,
            storage: "local".into(),
        });
    }
    items.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.name.cmp(&a.name)));
    Ok(Json(items))
}

/// 删除媒体库中的单个文件
pub async fn delete_media(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>> {
    let name = safe_filename(params.get("name").map(|s| s.as_str()).unwrap_or(""))?;
    let (mode, cfg) = state.with_conn(|conn| {
        let mode = storage_type(conn);
        let cfg = if mode == "r2" { Some(load_r2_config(conn)?) } else { None };
        Ok((mode, cfg))
    })?;
    if mode == "r2" {
        let cfg = cfg.ok_or_else(|| AppError::BadRequest("R2 配置不可用".into()))?;
        delete_object(&cfg, &format!("images/{name}")).await?;
    } else {
        let path = Path::new("uploads").join(&name);
        if !path.is_file() {
            return Err(AppError::NotFound("文件不存在".into()));
        }
        tokio::fs::remove_file(&path)
            .await
            .map_err(|e| AppError::Internal(format!("删除文件失败: {e}")))?;
        let _ = state.with_conn(|conn| {
            conn.execute(
                "DELETE FROM media_index WHERE filename = ?1",
                rusqlite::params![name],
            )?;
            Ok(())
        });
    }
    Ok(Json(json!({ "ok": true, "name": name })))
}
