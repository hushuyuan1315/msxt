//! 文章表情回应（与 VanBlog 评论区顶部的 6 个表情一致）。
//! 默认全为 0，不预置任何假数据；前端持久化本地点赞状态，重复点击可取消。

use crate::{
    error::{AppError, Result},
    models::ReactionPayload,
    security::client_ip,
    state::AppState,
};
use axum::{
    extract::{ConnectInfo, Path, State},
    http::header::HeaderMap,
    Json,
};
use rusqlite::params;
use serde::Serialize;
use std::net::SocketAddr;

pub const EMOJIS: [&str; 6] = ["👍", "❤️", "😄", "🎉", "🤔", "👀"];

#[derive(Debug, Serialize)]
pub struct ReactionItem {
    pub emoji: String,
    pub count: i64,
}

pub fn reactions_for_post(
    conn: &rusqlite::Connection,
    slug: &str,
) -> Result<Vec<ReactionItem>> {
    let post_id: Option<i64> = conn
        .query_row(
            "SELECT id FROM posts WHERE slug = ?1",
            params![slug],
            |r| r.get(0),
        )
        .ok();
    let Some(post_id) = post_id else {
        return Ok(EMOJIS
            .iter()
            .map(|e| ReactionItem { emoji: (*e).into(), count: 0 })
            .collect());
    };
    let mut stmt = conn.prepare(
        "SELECT emoji, count FROM post_reactions WHERE post_id = ?1",
    )?;
    let rows = stmt
        .query_map(params![post_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<std::collections::HashMap<String, i64>>>()?;
    Ok(EMOJIS
        .iter()
        .map(|e| ReactionItem {
            emoji: (*e).into(),
            count: *rows.get(*e).unwrap_or(&0),
        })
        .collect())
}

pub async fn get_reactions(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<ReactionItem>>> {
    state.with_conn(|conn| Ok(Json(reactions_for_post(conn, &slug)?)))
}

pub async fn post_reaction(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    connect: ConnectInfo<SocketAddr>,
    Json(payload): Json<ReactionPayload>,
) -> Result<Json<Vec<ReactionItem>>> {
    if !EMOJIS.contains(&payload.emoji.as_str()) {
        return Err(AppError::BadRequest("不支持的表情".into()));
    }
    let ip = client_ip(&headers, Some(connect));
    if let Err(secs) = state.security.limiter.check(&format!("reaction:{ip}"), 40, 60) {
        return Err(AppError::rate_limited(secs));
    }
    let delta: i64 = if payload.liked { 1 } else { -1 };
    state.with_conn(|conn| {
        let post_id: i64 = conn.query_row(
            "SELECT id FROM posts WHERE slug = ?1 AND status = 'published'",
            params![slug],
            |r| r.get(0),
        )?;
        conn.execute(
            "INSERT INTO post_reactions (post_id, emoji, count) VALUES (?1, ?2, MAX(0, ?3)) \
             ON CONFLICT(post_id, emoji) DO UPDATE SET count = MAX(0, count + ?3)",
            params![post_id, payload.emoji, delta],
        )?;
        Ok(())
    })?;
    state.with_conn(|conn| Ok(Json(reactions_for_post(conn, &slug)?)))
}
