//! Cloudflare D1 参数化查询层。
//!
//! 重要：D1 底层就是 SQLite，因此 **同样必须防 SQL 注入**。
//! CF 的边缘 WAF 只能挡一部分扫描流量，挡不住应用层的 `' OR 1=1 --`；
//! 真正的防线是 `prepare(静态SQL).bind_refs(参数)`，与本地 rusqlite 的
//! `prepare() + params![]` 属于同一套预编译参数绑定机制。
//!
//! 安全约定（与 msxtbackend/src/db.rs 完全一致）：
//! 1. 外部输入只能出现在 bind 参数中，绝不拼接进 SQL 文本；
//! 2. 动态 WHERE 由固定片段 + `?` 占位符组装，ORDER BY 走静态白名单；
//! 3. D1 单次 prepare 只执行一条语句，天然阻断 `;` 堆叠注入。

use serde::de::DeserializeOwned;
use worker::{
    d1::{D1Database, D1PreparedStatement, D1Result},
    Result as WorkerResult,
};
pub use worker::d1::D1Type;

pub const POST_SELECT: &str = "SELECT p.*, c.name AS category_name, c.slug AS category_slug \
    FROM posts p LEFT JOIN categories c ON c.id = p.category_id";
pub const COMMENT_SELECT: &str = "SELECT cm.*, p.title AS post_title, p.slug AS post_slug \
    FROM comments cm LEFT JOIN posts p ON p.id = cm.post_id";

/// 真置顶始终最前，其次精选，再按所选排序字段（与 msxtbackend、静态快照一致）
const ORDER_DEFAULT: &str = "p.pinned DESC, p.featured DESC, p.published_at DESC, p.id DESC";
const ORDER_POPULAR: &str = "p.pinned DESC, p.featured DESC, p.view_count DESC, p.published_at DESC";
const ORDER_LIKES: &str = "p.pinned DESC, p.featured DESC, p.like_count DESC, p.published_at DESC";
const ORDER_OLDEST: &str = "p.pinned DESC, p.featured DESC, p.published_at ASC";

pub fn text(s: &str) -> D1Type<'_> {
    D1Type::Text(s)
}

pub fn integer(n: i64) -> D1Type<'static> {
    D1Type::Integer(n.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
}

/// 超过 i32 的计数（如 R2 字节数）用 REAL 绑定，JS/D1 可精确表示到 2^53
pub fn big_int(n: i64) -> D1Type<'static> {
    D1Type::Real(n as f64)
}

pub fn escape_like(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// 排序白名单：与 msxtbackend/src/handlers/posts.rs 保持一致
pub fn order_by(sort: Option<&str>) -> &'static str {
    match sort {
        Some("popular") => ORDER_POPULAR,
        Some("likes") => ORDER_LIKES,
        Some("oldest") => ORDER_OLDEST,
        _ => ORDER_DEFAULT,
    }
}

/// 文章列表查询构造：仅返回静态常量/白名单 SQL 与绑定值
pub fn build_post_query(
    category: Option<&str>,
    tag: Option<&str>,
    q: Option<&str>,
    sort: Option<&str>,
) -> (String, String, Vec<String>) {
    let mut where_parts = vec!["p.status = 'published'".to_string()];
    let mut binds: Vec<String> = Vec::new();

    if let Some(category) = category.filter(|s| !s.is_empty()) {
        where_parts.push("(c.slug = ? OR c.name = ?)".into());
        binds.push(category.to_string());
        binds.push(category.to_string());
    }
    if let Some(tag) = tag.filter(|s| !s.is_empty()) {
        where_parts.push("EXISTS (SELECT 1 FROM json_each(p.tags) WHERE value = ?)".into());
        binds.push(tag.to_string());
    }
    if let Some(q) = q.filter(|s| !s.trim().is_empty()) {
        let like = format!("%{}%", escape_like(q.trim()));
        where_parts.push("(p.title LIKE ? ESCAPE '\\' OR p.summary LIKE ? ESCAPE '\\' OR p.content LIKE ? ESCAPE '\\' OR p.tags LIKE ? ESCAPE '\\')".into());
        for _ in 0..4 {
            binds.push(like.clone());
        }
    }

    let where_sql = where_parts.join(" AND ");
    let count_sql = format!(
        "SELECT COUNT(*) AS total FROM posts p LEFT JOIN categories c ON c.id = p.category_id WHERE {where_sql}"
    );
    let list_sql = format!(
        "{POST_SELECT} WHERE {where_sql} ORDER BY {} LIMIT ? OFFSET ?",
        order_by(sort)
    );
    (count_sql, list_sql, binds)
}

/// D1 仓储入口：所有 SQL 都必须经此执行，统一走预编译 + 参数绑定
pub struct D1Repo {
    db: D1Database,
}

impl D1Repo {
    pub fn new(db: D1Database) -> Self {
        Self { db }
    }

    fn prepared<'a>(
        &self,
        sql: &str,
        args: &'a [D1Type<'a>],
    ) -> WorkerResult<D1PreparedStatement> {
        Ok(self.db.prepare(sql).bind_refs(args.iter())?)
    }

    pub async fn first<T: DeserializeOwned>(
        &self,
        sql: &str,
        args: &[D1Type<'_>],
    ) -> WorkerResult<Option<T>> {
        self.prepared(sql, args)?.first(None).await
    }

    pub async fn all<T: DeserializeOwned>(
        &self,
        sql: &str,
        args: &[D1Type<'_>],
    ) -> WorkerResult<Vec<T>> {
        self.prepared(sql, args)?.all().await?.results()
    }

    pub async fn run(&self, sql: &str, args: &[D1Type<'_>]) -> WorkerResult<D1Result> {
        self.prepared(sql, args)?.run().await
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_input_never_enters_sql() {
        for payload in [
            "' OR 1=1 --",
            "'; DROP TABLE posts; --",
            "x' UNION SELECT password_hash FROM users --",
        ] {
            let (count_sql, list_sql, binds) =
                build_post_query(Some(payload), Some(payload), Some(payload), Some(payload));
            for sql in [&count_sql, &list_sql] {
                assert!(!sql.contains(payload));
                assert!(!sql.contains("DROP"));
                assert!(!sql.contains("--"));
            }
            assert_eq!(count_sql.matches('?').count(), binds.len());
            assert_eq!(list_sql.matches('?').count(), binds.len() + 2);
        }
    }
}
