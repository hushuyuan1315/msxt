//! 站点数据维护：一键清除初始化时写入的示例内容（假文章/假评论/假阅读点赞数）。

use crate::{
    auth::AdminAuth,
    error::Result,
    state::AppState,
};
use axum::{extract::State, Json};
use rusqlite::params;
use serde_json::json;

const DEMO_SLUGS: [&str; 6] = [
    "rust-axum-sqlite-blog",
    "vue-36-vapor-mode-first-look",
    "quiet-markdown-rendering",
    "personal-site-design-checklist",
    "async-task-leak-debugging",
    "books-beyond-code",
];

pub async fn reset_demo(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>> {
    let result = state.with_conn(|conn| {
        let mut removed_posts = 0usize;
        for slug in DEMO_SLUGS {
            // 级联删除对应评论
            removed_posts += conn.execute("DELETE FROM posts WHERE slug = ?1", params![slug])?;
        }
        let removed_comments = conn.execute(
            "DELETE FROM comments WHERE author IN ('林间风','阿澈') OR email = 'lin@example.com'",
            [],
        )?;
        let removed_projects = conn.execute(
            "DELETE FROM projects WHERE title IN ('码上星途','Axum Lite','Vapor Lab')",
            [],
        )?;
        let removed_contacts = conn.execute(
            "DELETE FROM contacts WHERE value IN ('hello@msxt.dev','msxt_dev','github.com/msxt')",
            [],
        )?;
        let cleared_visits = conn.execute("DELETE FROM visit_logs", [])?;
        // 其余文章若有示例期累计的虚假阅读/点赞数，一并归零
        let reset_counters = conn.execute(
            "UPDATE posts SET view_count = 0, like_count = 0 WHERE view_count != 0 OR like_count != 0",
            [],
        )?;
        Ok(json!({
            "ok": true,
            "deleted_posts": removed_posts,
            "deleted_comments": removed_comments,
            "deleted_projects": removed_projects,
            "deleted_contacts": removed_contacts,
            "cleared_visits": cleared_visits,
            "reset_counters": reset_counters,
        }))
    })?;
    Ok(Json(result))
}
