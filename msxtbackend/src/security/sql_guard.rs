//! SQL 注入防护回归测试：直接调用真实 handler 与查询构造函数，
//! 确保所有外部输入都走预编译参数绑定，而非拼进 SQL 文本。

#[cfg(test)]
mod tests {
    use crate::{
        db::init_db,
        handlers::posts::{build_post_query, list_posts, PostQuery},
        models::now_rfc3339,
        security::Security,
        state::AppState,
    };
    use axum::extract::{Query, State};
    use rusqlite::params;
    use std::sync::{Arc, Mutex};

    fn test_state() -> AppState {
        let conn = init_db(":memory:").unwrap();
        // 清掉 init_db 自带的种子内容，保证断言精确可复现
        conn.execute_batch(
            "DELETE FROM comments; DELETE FROM posts; DELETE FROM categories; DELETE FROM visit_logs;",
        )
        .unwrap();
        let now = now_rfc3339();
        conn.execute(
            "INSERT INTO categories (name, slug, created_at) VALUES (?1, ?2, ?3)",
            params!["技术", "tech", &now],
        )
        .unwrap();
        let cat_id: i64 = conn
            .query_row("SELECT id FROM categories WHERE slug = 'tech'", [], |r| r.get(0))
            .unwrap();
        for (title, slug, status, tags, views) in [
            ("Rust 预编译查询", "rust-prepared", "published", r#"["rust"]"#, 10),
            ("Vue Vapor 笔记", "vue-vapor", "published", r#"["vue"]"#, 5),
            ("未发布草稿", "secret-draft", "draft", r#"["rust"]"#, 99),
        ] {
            conn.execute(
                "INSERT INTO posts (title, slug, summary, content, category_id, tags, status, view_count, published_at, created_at, updated_at) \
                 VALUES (?1, ?2, '', '正文内容', ?3, ?4, ?5, ?6, ?7, ?7, ?7)",
                params![title, slug, cat_id, tags, status, views, &now],
            )
            .unwrap();
        }
        AppState {
            db: Arc::new(Mutex::new(conn)),
            jwt_secret: "test-secret".into(),
            security: Security::from_env_with_secret("test-secret"),
        }
    }

    fn assert_db_intact(state: &AppState) {
        let (total, published, drafts): (i64, i64, i64) = state
            .with_conn(|conn| {
                Ok(conn.query_row(
                    "SELECT COUNT(*), \
                        SUM(CASE WHEN status = 'published' THEN 1 ELSE 0 END), \
                        SUM(CASE WHEN status = 'draft' THEN 1 ELSE 0 END) \
                     FROM posts",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?)
            })
            .unwrap();
        assert_eq!(total, 3, "posts 表行数发生变化，疑似堆叠注入");
        assert_eq!(published, 2);
        assert_eq!(drafts, 1);
    }

    #[tokio::test]
    async fn injection_payloads_are_bound_as_values() {
        let state = test_state();
        let payloads = [
            "' OR '1'='1",
            "' OR 1=1 --",
            "'; DROP TABLE posts; --",
            "x' UNION SELECT password_hash FROM users --",
            "%' OR 1=1 --",
            "rust' AND 1=1 --",
            "\\%",
            "_",
            "'; UPDATE posts SET status='published' WHERE slug='secret-draft'; --",
        ];

        for payload in payloads {
            // 搜索框注入
            let query = PostQuery {
                page: None,
                page_size: None,
                category: None,
                tag: None,
                q: Some(payload.into()),
                sort: None,
            };
            let res = list_posts(State(state.clone()), Query(query)).await.unwrap();
            assert!(
                res.0.items.iter().all(|p| p.slug != "secret-draft"),
                "payload {payload:?} 越过 published 过滤"
            );
            assert_eq!(res.0.total, 0, "payload {payload:?} 被当成 SQL 逻辑执行");
            assert_db_intact(&state);

            // 分类筛选注入
            let query = PostQuery {
                page: None,
                page_size: None,
                category: Some(payload.into()),
                tag: None,
                q: None,
                sort: None,
            };
            let res = list_posts(State(state.clone()), Query(query)).await.unwrap();
            assert_eq!(res.0.total, 0, "category payload {payload:?} 被当成 SQL 逻辑执行");
            assert_db_intact(&state);

            // 标签筛选注入
            let query = PostQuery {
                page: None,
                page_size: None,
                category: None,
                tag: Some(payload.into()),
                q: None,
                sort: None,
            };
            let res = list_posts(State(state.clone()), Query(query)).await.unwrap();
            assert_eq!(res.0.total, 0, "tag payload {payload:?} 被当成 SQL 逻辑执行");
            assert_db_intact(&state);
        }
    }

    #[tokio::test]
    async fn sort_is_whitelisted_and_never_interpolated() {
        let state = test_state();
        for payload in [
            "published_at DESC; DROP TABLE posts; --",
            "(SELECT password_hash FROM users LIMIT 1)",
            "view_count DESC, (SELECT 1)",
            "random-custom-direction",
        ] {
            let res = list_posts(
                State(state.clone()),
                Query(PostQuery {
                    page: None,
                    page_size: None,
                    category: None,
                    tag: None,
                    q: None,
                    sort: Some(payload.into()),
                }),
            )
            .await
            .unwrap();
            assert_eq!(res.0.total, 2);
            assert_db_intact(&state);
        }
    }

    #[tokio::test]
    async fn sql_text_only_contains_constants_and_placeholders() {
        let payloads = [
            "' OR 1=1 --",
            "'; DROP TABLE posts; --",
            "UNION SELECT * FROM users",
            "published_at DESC; DROP TABLE posts; --",
        ];
        for payload in payloads {
            let (count_sql, list_sql, binds) = build_post_query(&PostQuery {
                page: None,
                page_size: None,
                category: Some(payload.into()),
                tag: Some(payload.into()),
                q: Some(payload.into()),
                sort: Some(payload.into()),
            });
            for sql in [&count_sql, &list_sql] {
                assert!(!sql.contains(payload), "用户输入泄漏进 SQL 文本: {sql}");
                assert!(!sql.contains("DROP"), "SQL 文本出现危险关键字: {sql}");
                assert!(!sql.contains("--"), "SQL 文本出现注释符: {sql}");
            }
            assert_eq!(count_sql.matches('?').count(), binds.len());
            // 列表语句在筛选参数基础上额外绑定 LIMIT ? OFFSET ?
            assert_eq!(list_sql.matches('?').count(), binds.len() + 2);
        }
    }

    #[tokio::test]
    async fn like_wildcards_are_escaped_literally() {
        let state = test_state();
        // 输入只有通配符时，不应匹配到任何文章
        for q in ["%", "_", "\\%", "\\_"] {
            let res = list_posts(
                State(state.clone()),
                Query(PostQuery {
                    page: None,
                    page_size: None,
                    category: None,
                    tag: None,
                    q: Some(q.into()),
                    sort: None,
                }),
            )
            .await
            .unwrap();
            assert_eq!(res.0.total, 0, "LIKE 通配符 {q:?} 未被字面转义");
        }
        // 普通关键词仍可正常检索
        let res = list_posts(
            State(state.clone()),
            Query(PostQuery {
                page: None,
                page_size: None,
                category: None,
                tag: None,
                q: Some("Vapor".into()),
                sort: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(res.0.total, 1);
        assert_eq!(res.0.items[0].slug, "vue-vapor");
    }
}
