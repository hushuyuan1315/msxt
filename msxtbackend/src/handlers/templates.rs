//! 文章模板 CRUD（对齐 VanBlog /admin/site/template）。

use crate::{
    auth::AdminAuth,
    db::row_to_template,
    error::{AppError, Result},
    models::{now_rfc3339, ArticleTemplate, TemplatePayload},
    state::AppState,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use rusqlite::{params, OptionalExtension};

pub async fn admin_list_templates(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
) -> Result<Json<Vec<ArticleTemplate>>> {
    state.with_conn(|conn| {
        let mut stmt = conn.prepare("SELECT * FROM templates ORDER BY updated_at DESC, id DESC")?;
        let items = stmt
            .query_map([], row_to_template)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(items))
    })
}

pub async fn admin_create_template(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Json(payload): Json<TemplatePayload>,
) -> Result<(StatusCode, Json<ArticleTemplate>)> {
    let name = payload.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("模板名称不能为空".into()));
    }
    let now = now_rfc3339();
    let id = state.with_conn(|conn| {
        conn.execute(
            "INSERT INTO templates (name, description, content, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                name,
                payload.description.unwrap_or_default(),
                payload.content.unwrap_or_default(),
                now,
                now,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    })?;
    let item = state.with_conn(|conn| {
        Ok(conn.query_row("SELECT * FROM templates WHERE id = ?1", params![id], row_to_template)?)
    })?;
    Ok((StatusCode::CREATED, Json(item)))
}

pub async fn admin_update_template(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<serde_json::Value>,
) -> Result<Json<ArticleTemplate>> {
    state.with_conn(|conn| {
        let exists: Option<i64> = conn
            .query_row("SELECT id FROM templates WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?;
        if exists.is_none() {
            return Err(AppError::NotFound("模板不存在".into()));
        }
        let get = |key: &str| payload.get(key).and_then(|v| v.as_str()).map(str::to_string);
        let name = match get("name") {
            Some(n) if !n.trim().is_empty() => n.trim().to_string(),
            Some(_) => return Err(AppError::BadRequest("模板名称不能为空".into())),
            None => conn.query_row("SELECT name FROM templates WHERE id = ?1", params![id], |r| r.get(0))?,
        };
        let field = |key: &str, col: &str| -> Result<String> {
            match payload.get(key) {
                Some(v) if v.is_string() => Ok(v.as_str().unwrap_or("").to_string()),
                _ => Ok(conn.query_row(
                    &format!("SELECT {col} FROM templates WHERE id = ?1"),
                    params![id],
                    |r| r.get(0),
                )?),
            }
        };
        let description = field("description", "description")?;
        let content = field("content", "content")?;
        conn.execute(
            "UPDATE templates SET name = ?1, description = ?2, \
             content = ?3, updated_at = ?4 WHERE id = ?5",
            params![name, description, content, now_rfc3339(), id],
        )?;
        Ok(())
    })?;
    let item = state.with_conn(|conn| {
        Ok(conn.query_row("SELECT * FROM templates WHERE id = ?1", params![id], row_to_template)?)
    })?;
    Ok(Json(item))
}

pub async fn admin_delete_template(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    state.with_conn(|conn| {
        let deleted = conn.execute("DELETE FROM templates WHERE id = ?1", params![id])?;
        if deleted == 0 {
            return Err(AppError::NotFound("模板不存在".into()));
        }
        Ok(StatusCode::NO_CONTENT)
    })
}
