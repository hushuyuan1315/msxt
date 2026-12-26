use crate::{
    auth::AdminAuth,
    db::row_to_project,
    error::{AppError, Result},
    models::{now_rfc3339, Project, ProjectPayload},
    state::AppState,
};
use axum::{extract::{Path, State}, Json};
use rusqlite::params;

pub async fn list_projects(State(state): State<AppState>) -> Result<Json<Vec<Project>>> {
    state.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT * FROM projects ORDER BY sort_order ASC, id ASC",
        )?;
        let rows = stmt.query_map([], row_to_project)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(Json(items))
    })
}

pub async fn admin_create_project(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Json(payload): Json<ProjectPayload>,
) -> Result<Json<Project>> {
    if payload.title.trim().is_empty() {
        return Err(AppError::BadRequest("项目名称不能为空".into()));
    }
    state.with_conn(|conn| {
        conn.execute(
            "INSERT INTO projects (icon_url, icon_text, title, description, link_text, link, sort_order, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                payload.icon_url.unwrap_or_default().trim(),
                payload.icon_text.unwrap_or_default().trim(),
                payload.title.trim(),
                payload.description.unwrap_or_default().trim(),
                payload.link_text.unwrap_or_else(|| "查看详情".into()).trim(),
                payload.link.unwrap_or_default().trim(),
                payload.sort_order.unwrap_or(0),
                now_rfc3339(),
            ],
        )?;
        let id = conn.last_insert_rowid();
        conn.query_row("SELECT * FROM projects WHERE id = ?1", params![id], row_to_project)
            .map(Json)
            .map_err(Into::into)
    })
}

pub async fn admin_update_project(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<ProjectPayload>,
) -> Result<Json<Project>> {
    if payload.title.trim().is_empty() {
        return Err(AppError::BadRequest("项目名称不能为空".into()));
    }
    state.with_conn(|conn| {
        let exists: i64 = conn.query_row(
            "SELECT COUNT(*) FROM projects WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        if exists == 0 {
            return Err(AppError::NotFound("项目不存在".into()));
        }
        conn.execute(
            "UPDATE projects SET icon_url = ?1, icon_text = ?2, title = ?3, description = ?4, \
             link_text = ?5, link = ?6, sort_order = ?7 WHERE id = ?8",
            params![
                payload.icon_url.unwrap_or_default().trim(),
                payload.icon_text.unwrap_or_default().trim(),
                payload.title.trim(),
                payload.description.unwrap_or_default().trim(),
                payload.link_text.unwrap_or_else(|| "查看详情".into()).trim(),
                payload.link.unwrap_or_default().trim(),
                payload.sort_order.unwrap_or(0),
                id,
            ],
        )?;
        conn.query_row("SELECT * FROM projects WHERE id = ?1", params![id], row_to_project)
            .map(Json)
            .map_err(Into::into)
    })
}

pub async fn admin_delete_project(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<axum::http::StatusCode> {
    state.with_conn(|conn| {
        let affected = conn.execute("DELETE FROM projects WHERE id = ?1", params![id])?;
        if affected == 0 {
            return Err(AppError::NotFound("项目不存在".into()));
        }
        Ok(axum::http::StatusCode::NO_CONTENT)
    })
}
