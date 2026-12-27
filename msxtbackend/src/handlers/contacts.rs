use crate::{
    auth::AdminAuth,
    db::row_to_contact,
    error::{AppError, Result},
    models::{now_rfc3339, Contact, ContactPayload},
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use std::collections::HashMap;
use chrono::Utc;
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;

pub async fn list_contacts(State(state): State<AppState>) -> Result<Json<Vec<Contact>>> {
    state.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, label, value, type FROM contacts ORDER BY id ASC",
        )?;
        let items = stmt
            .query_map([], row_to_contact)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(items))
    })
}

fn normalize_kind(payload: &ContactPayload) -> Result<&'static str> {
    match payload.kind.as_deref().unwrap_or("text") {
        "text" => Ok("text"),
        "link" => Ok("link"),
        "image" => Ok("image"),
        _ => Err(AppError::BadRequest("联系方式类型仅支持 text / link / image".into())),
    }
}

fn validate_payload(payload: &ContactPayload, kind: &str) -> Result<()> {
    if payload.label.trim().is_empty() {
        return Err(AppError::BadRequest("请填写联系方式名称".into()));
    }
    let value = payload.value.trim();
    if value.is_empty() {
        return Err(AppError::BadRequest("请填写联系方式内容".into()));
    }
    match kind {
        "link" if !value.starts_with("https://") && !value.starts_with("http://") && !value.starts_with("mailto:") => {
            return Err(AppError::BadRequest("链接需以 https://、http:// 或 mailto: 开头".into()));
        }
        // 云端 R2 返回站内相对路径（/cdn-cgi/image/.../api/media/file?name=...），与本地 /uploads/ 一并放行
        "image" if !(value.starts_with('/') && !value.starts_with("//"))
            && !value.starts_with("https://") && !value.starts_with("http://") => {
            return Err(AppError::BadRequest("图片请上传文件或填写 http(s) 图片地址".into()));
        }
        _ => {}
    }
    Ok(())
}

pub async fn admin_create_contact(
    _admin: AdminAuth,
    State(state): State<AppState>,
    Json(payload): Json<ContactPayload>,
) -> Result<(StatusCode, Json<Contact>)> {
    let kind = normalize_kind(&payload)?;
    validate_payload(&payload, kind)?;
    let contact = state.with_conn(|conn| {
        conn.execute(
            "INSERT INTO contacts (label, value, type) VALUES (?1, ?2, ?3)",
            params![payload.label.trim(), payload.value.trim(), kind],
        )?;
        let id = conn.last_insert_rowid();
        Ok(conn.query_row(
            "SELECT id, label, value, type FROM contacts WHERE id = ?1",
            params![id],
            row_to_contact,
        )?)
    })?;
    Ok((StatusCode::CREATED, Json(contact)))
}

pub async fn admin_update_contact(
    _admin: AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<ContactPayload>,
) -> Result<Json<Contact>> {
    let kind = normalize_kind(&payload)?;
    validate_payload(&payload, kind)?;
    let contact = state.with_conn(|conn| {
        let rows = conn.execute(
            "UPDATE contacts SET label = ?1, value = ?2, type = ?3 WHERE id = ?4",
            params![payload.label.trim(), payload.value.trim(), kind, id],
        )?;
        if rows == 0 {
            return Err(AppError::NotFound("联系方式不存在".into()));
        }
        Ok(conn.query_row(
            "SELECT id, label, value, type FROM contacts WHERE id = ?1",
            params![id],
            row_to_contact,
        )?)
    })?;
    Ok(Json(contact))
}

pub async fn admin_delete_contact(
    _admin: AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    state.with_conn(|conn| {
        let rows = conn.execute("DELETE FROM contacts WHERE id = ?1", params![id])?;
        if rows == 0 {
            return Err(AppError::NotFound("联系方式不存在".into()));
        }
        Ok(())
    })?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct TrackPayload {
    pub visitor_key: Option<String>,
    pub path: Option<String>,
}

/// 记录一次真实访问；同一浏览器会话只记录一次，服务端按 visitor_key 去重。
pub async fn record_visit(
    State(state): State<AppState>,
    Json(payload): Json<TrackPayload>,
) -> Result<Json<serde_json::Value>> {
    let key = payload
        .visitor_key
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect::<String>();
    if key.len() < 8 {
        return Err(AppError::BadRequest("缺少有效的访客标识".into()));
    }
    let path = payload.path.unwrap_or_default().chars().take(200).collect::<String>();
    let now = Utc::now();
    let day = now.format("%Y-%m-%d").to_string();

    state.with_conn(|conn| {
        // 前端每次会话只上报一次；服务端按 visitor_key 统计独立访客、按记录数统计访问次数
        conn.execute(
            "INSERT INTO visit_logs (day, visitor_key, path, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![day, key, path, now_rfc3339()],
        )?;
        let (visitors, site_views): (i64, i64) = conn.query_row(
            "SELECT COUNT(DISTINCT visitor_key), COUNT(*) FROM visit_logs",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(Json(json!({ "visitors": visitors, "site_views": site_views, "today": day })))
    })
}

pub async fn admin_clear_visits(
    _admin: AdminAuth,
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>> {
    state.with_conn(|conn| {
        conn.execute("DELETE FROM visit_logs", [])?;
        Ok(Json(json!({ "visitors": 0 })))
    })
}

/// VanBlog Dashboard 风格的按天 UV / PV 趋势数据
pub async fn admin_visits_trend(
    _admin: AdminAuth,
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<serde_json::Value>> {
    let days = query
        .get("days")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(14)
        .clamp(1, 90);
    let today = Utc::now().date_naive();
    let mut dates = Vec::with_capacity(days as usize);
    for i in (0..days).rev() {
        dates.push((today - chrono::Duration::days(i)).format("%Y-%m-%d").to_string());
    }
    state.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT day, COUNT(DISTINCT visitor_key) AS uv, COUNT(*) AS pv \
             FROM visit_logs GROUP BY day ORDER BY day ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
        })?;
        let mut map = std::collections::HashMap::new();
        for row in rows {
            let (d, uv, pv) = row?;
            map.insert(d, (uv, pv));
        }
        let grid: Vec<serde_json::Value> = dates
            .iter()
            .map(|d| {
                let (uv, pv) = map.get(d).copied().unwrap_or((0, 0));
                json!({ "date": d, "uv": uv, "pv": pv })
            })
            .collect();
        Ok(Json(json!({ "days": days, "grid": grid })))
    })
}
