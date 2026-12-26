use crate::{
    auth::{hash_password, verify_password},
    error::{AppError, Result},
        models::{
            estimate_reading_time, extract_summary, now_rfc3339, AuthUser, Category, Comment,
            Contact, Post, PostSummary, Project, SiteSettings,
        },
};
use chrono::{Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::path::Path;

/// SQL 安全约定（本地 SQLite 与 Cloudflare D1 一致）：
/// 1. 所有来自请求/环境的外部值一律通过 `?1`/`?N` 绑定参数传入，禁止字符串插值进 SQL 文本；
/// 2. `format!` 只允许拼接本文件内的常量片段（如 POST_SELECT）与固定白名单 SQL 片段；
/// 3. 所有语句经 `prepare()` 预编译后绑定参数执行，SQLite 单语句预编译天然阻断堆叠注入（`;` 多语句）。
pub const POST_SELECT: &str = "SELECT p.*, c.name AS category_name, c.slug AS category_slug \
    FROM posts p LEFT JOIN categories c ON c.id = p.category_id";

pub const COMMENT_SELECT: &str = "SELECT cm.*, p.title AS post_title, p.slug AS post_slug \
    FROM comments cm LEFT JOIN posts p ON p.id = cm.post_id";

pub fn init_db(path: &str) -> Result<Connection> {
    if let Some(parent) = Path::new(path).parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| AppError::Internal(format!("创建数据目录失败: {e}")))?;
    }
    let conn = Connection::open(path)?;
    // 开启预编译语句缓存：重复语句复用已编译的 prepared statement，只替换绑定参数
    conn.set_prepared_statement_cache_capacity(128);
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            username TEXT NOT NULL UNIQUE,
            password_hash TEXT NOT NULL,
            display_name TEXT NOT NULL,
            email TEXT,
            must_change_password INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS categories (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE,
            slug TEXT NOT NULL UNIQUE,
            parent_id INTEGER REFERENCES categories(id) ON DELETE SET NULL,
            hidden INTEGER NOT NULL DEFAULT 0,
            sort_order INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS posts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            slug TEXT NOT NULL UNIQUE,
            summary TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL,
            cover_url TEXT NOT NULL DEFAULT '',
            category_id INTEGER REFERENCES categories(id) ON DELETE SET NULL,
            tags TEXT NOT NULL DEFAULT '[]',
            status TEXT NOT NULL DEFAULT 'draft',
            pinned INTEGER NOT NULL DEFAULT 0,
            featured INTEGER NOT NULL DEFAULT 0,
            view_count INTEGER NOT NULL DEFAULT 0,
            like_count INTEGER NOT NULL DEFAULT 0,
            reading_time INTEGER NOT NULL DEFAULT 1,
            published_at TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_posts_status_published ON posts(status, published_at DESC);
        CREATE INDEX IF NOT EXISTS idx_posts_category ON posts(category_id);

        CREATE TABLE IF NOT EXISTS comments (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            post_id INTEGER NOT NULL REFERENCES posts(id) ON DELETE CASCADE,
            author TEXT NOT NULL,
            email TEXT NOT NULL DEFAULT '',
            website TEXT NOT NULL DEFAULT '',
            parent_id INTEGER REFERENCES comments(id) ON DELETE SET NULL,
            like_count INTEGER NOT NULL DEFAULT 0,
            device TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'approved',
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_comments_post ON comments(post_id, created_at DESC);

        CREATE TABLE IF NOT EXISTS post_reactions (
            post_id INTEGER NOT NULL REFERENCES posts(id) ON DELETE CASCADE,
            emoji TEXT NOT NULL,
            count INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (post_id, emoji)
        );

        CREATE TABLE IF NOT EXISTS upload_sessions (
            id TEXT PRIMARY KEY,
            filename TEXT NOT NULL,
            ext TEXT NOT NULL,
            mime TEXT NOT NULL,
            total_size INTEGER NOT NULL,
            chunk_size INTEGER NOT NULL,
            total_chunks INTEGER NOT NULL,
            sha256 TEXT NOT NULL,
            uploaded_chunks TEXT NOT NULL DEFAULT '[]',
            status TEXT NOT NULL DEFAULT 'active',
            final_name TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_upload_sessions_updated ON upload_sessions(updated_at);

        CREATE TABLE IF NOT EXISTS media_index (
            sha256 TEXT NOT NULL,
            ext TEXT NOT NULL,
            filename TEXT NOT NULL,
            PRIMARY KEY (sha256, ext)
        );

        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS projects (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            icon_url TEXT NOT NULL DEFAULT '',
            icon_text TEXT NOT NULL DEFAULT '',
            title TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            link_text TEXT NOT NULL DEFAULT '查看详情',
            link TEXT NOT NULL DEFAULT '',
            sort_order INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS contacts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            label TEXT NOT NULL,
            value TEXT NOT NULL,
            type TEXT NOT NULL DEFAULT 'text'
        );

        CREATE TABLE IF NOT EXISTS visit_logs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            day TEXT NOT NULL,
            visitor_key TEXT NOT NULL,
            path TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_visit_logs_day ON visit_logs(day);
        CREATE INDEX IF NOT EXISTS idx_visit_logs_visitor ON visit_logs(visitor_key);

        CREATE TABLE IF NOT EXISTS login_lockouts (
            scope TEXT PRIMARY KEY,
            failures INTEGER NOT NULL DEFAULT 0,
            locked_until INTEGER,
            hard_locked INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS templates (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        "#,
    )?;

    // 兼容旧库：移除联系方式上的 link / icon 列，保留已有数据
    let has_link = {
        let mut stmt = conn.prepare("PRAGMA table_info(contacts)")?;
        let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = false;
        for col in cols {
            if col? == "link" {
                found = true;
                break;
            }
        }
        found
    };
    if has_link {
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE contacts RENAME TO contacts_legacy;
             CREATE TABLE contacts (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 label TEXT NOT NULL,
                 value TEXT NOT NULL,
                 sort_order INTEGER NOT NULL DEFAULT 0
             );
             INSERT INTO contacts (id, label, value, sort_order)
                 SELECT id, label, value, sort_order FROM contacts_legacy;
             DROP TABLE contacts_legacy;
             COMMIT;",
        )?;
    }

    // 兼容旧库：联系方式增加类型字段（text / link / image），不改动已有数据
    let has_contact_type = {
        let mut stmt = conn.prepare("PRAGMA table_info(contacts)")?;
        let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = false;
        for col in cols {
            if col? == "type" {
                found = true;
                break;
            }
        }
        found
    };
    if !has_contact_type {
        conn.execute("ALTER TABLE contacts ADD COLUMN type TEXT NOT NULL DEFAULT 'text'", [])?;
    }

    // 兼容旧库：分类对齐 VanBlog（移除无展示入口的 description，增加上级分类/隐藏/排序）
    let cat_cols: Vec<String> = {
        let mut stmt = conn.prepare("PRAGMA table_info(categories)")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut cols = Vec::new();
        for c in rows { cols.push(c?); }
        cols
    };
    if cat_cols.iter().any(|c| c == "description")
        || !cat_cols.iter().any(|c| c == "parent_id")
        || !cat_cols.iter().any(|c| c == "hidden")
        || !cat_cols.iter().any(|c| c == "sort_order")
    {
        // legacy_alter_table 保证 posts.category_id 的外键仍指向 categories，而不是被改写到临时表
        conn.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA legacy_alter_table = ON; BEGIN;")?;
        conn.execute_batch(
            "ALTER TABLE categories RENAME TO categories_legacy;
             CREATE TABLE categories (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 name TEXT NOT NULL UNIQUE,
                 slug TEXT NOT NULL UNIQUE,
                 parent_id INTEGER REFERENCES categories(id) ON DELETE SET NULL,
                 hidden INTEGER NOT NULL DEFAULT 0,
                 sort_order INTEGER NOT NULL DEFAULT 0,
                 created_at TEXT NOT NULL
             );
             INSERT INTO categories (id, name, slug, created_at)
                 SELECT id, name, slug, created_at FROM categories_legacy;
             DROP TABLE categories_legacy;",
        )?;
        conn.execute_batch("COMMIT; PRAGMA legacy_alter_table = OFF; PRAGMA foreign_keys = ON;")?;
    }

    // 兼容旧库：补充邮箱绑定列
    let has_email = {
        let mut stmt = conn.prepare("PRAGMA table_info(users)")?;
        let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = false;
        for col in cols {
            if col? == "email" {
                found = true;
                break;
            }
        }
        found
    };
    if !has_email {
        conn.execute("ALTER TABLE users ADD COLUMN email TEXT", [])?;
    }
    conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_users_email ON users(email) WHERE email IS NOT NULL AND email != ''",
        [],
    )?;

    // 兼容旧库：补充「必须修改初始密码」标记；仍在使用默认 admin123 的账号需要强制改密
    let has_must_change = {
        let mut stmt = conn.prepare("PRAGMA table_info(users)")?;
        let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = false;
        for col in cols {
            if col? == "must_change_password" {
                found = true;
                break;
            }
        }
        found
    };
    if !has_must_change {
        conn.execute(
            "ALTER TABLE users ADD COLUMN must_change_password INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    {
        let mut stmt = conn.prepare("SELECT id, password_hash FROM users WHERE must_change_password = 0")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, hash) in rows {
            if verify_password("admin123", &hash) {
                conn.execute(
                    "UPDATE users SET must_change_password = 1 WHERE id = ?1",
                    params![id],
                )?;
            }
        }
    }

    // 兼容旧库：评论区对齐 VanBlog（网址、楼中楼、点赞、设备标识），旧数据不受影响
    let comment_cols: Vec<String> = {
        let mut stmt = conn.prepare("PRAGMA table_info(comments)")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut cols = Vec::new();
        for c in rows { cols.push(c?); }
        cols
    };
    for (col, ddl) in [
        ("website", "ALTER TABLE comments ADD COLUMN website TEXT NOT NULL DEFAULT ''"),
        ("parent_id", "ALTER TABLE comments ADD COLUMN parent_id INTEGER REFERENCES comments(id) ON DELETE SET NULL"),
        ("like_count", "ALTER TABLE comments ADD COLUMN like_count INTEGER NOT NULL DEFAULT 0"),
        ("device", "ALTER TABLE comments ADD COLUMN device TEXT NOT NULL DEFAULT ''"),
    ] {
        if !comment_cols.iter().any(|c| c == col) {
            conn.execute(ddl, [])?;
        }
    }

    // 兼容旧库：真置顶标记
    let post_cols: Vec<String> = {
        let mut stmt = conn.prepare("PRAGMA table_info(posts)")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut cols = Vec::new();
        for c in rows { cols.push(c?); }
        cols
    };
    if !post_cols.iter().any(|c| c == "pinned") {
        conn.execute("ALTER TABLE posts ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0", [])?;
    }

    seed(&conn)?;
    Ok(conn)
}

fn seed(conn: &Connection) -> Result<()> {
    let user_count: i64 = conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?;
    if user_count == 0 {
        // 仅当没有任何管理员时才自动创建初始管理员；已有管理员时不做任何改动。
        // 默认账号 admin / admin123，标记 must_change_password：首次登录进入后台后强制弹窗改密。
        // 邮箱保持未绑定，绑定后才会启用邮箱验证码登录。
        let init_user = std::env::var("INIT_ADMIN_USER")
            .unwrap_or_else(|_| "admin".into())
            .trim()
            .to_string();
        let init_user = if init_user.is_empty() { "admin".into() } else { init_user };
        let init_password = std::env::var("INIT_ADMIN_PASSWORD")
            .unwrap_or_else(|_| "admin123".into());
        let init_password = if init_password.trim().is_empty() { "admin123".into() } else { init_password };
        let init_name = std::env::var("INIT_ADMIN_DISPLAY_NAME")
            .unwrap_or_else(|_| "星途".into())
            .trim()
            .to_string();
        let init_name = if init_name.is_empty() { "星途".into() } else { init_name };
        let hash = hash_password(&init_password)?;
        conn.execute(
            "INSERT INTO users (username, password_hash, display_name, email, must_change_password, created_at) VALUES (?1, ?2, ?3, NULL, 1, ?4)",
            params![init_user, hash, init_name, now_rfc3339()],
        )?;
        tracing::warn!(
            "已自动创建初始管理员：账号={} 密码={}（首次登录进入后台后需强制修改密码）",
            init_user,
            init_password
        );
    }

    // 站点真实启用时间：只写入一次，页脚据此计算真实运行时长（不再硬编码天数）
    let now = now_rfc3339();
    conn.execute(
        "INSERT OR IGNORE INTO settings (key, value) VALUES ('site_created_at', ?1)",
        params![now],
    )?;

    // 示例内容默认关闭，避免假文章/假评论/假阅读点赞数污染真实站点；
    // 需要体验示例数据时显式设置 SEED_DEMO=1。
    let seed_demo = std::env::var("SEED_DEMO").as_deref() == Ok("1");
    if seed_demo {
        let cat_count: i64 = conn.query_row("SELECT COUNT(*) FROM categories", [], |r| r.get(0))?;
        if cat_count == 0 {
            let cats = [
                ("Rust 探索", "rust"),
                ("前端工程", "frontend"),
                ("技术随笔", "notes"),
                ("生活记录", "life"),
            ];
            for (name, slug) in cats {
                conn.execute(
                    "INSERT INTO categories (name, slug, created_at) VALUES (?1, ?2, ?3)",
                    params![name, slug, now],
                )?;
            }
        }

        let post_count: i64 = conn.query_row("SELECT COUNT(*) FROM posts", [], |r| r.get(0))?;
        if post_count == 0 {
            seed_posts(conn)?;
        }
    }

    let defaults = SiteSettings::default();
    let pairs = [
        ("site_title", defaults.site_title),
        ("site_subtitle", defaults.site_subtitle),
        ("author_name", defaults.author_name),
        ("author_bio", defaults.author_bio),
        ("author_avatar", defaults.author_avatar),
        ("author_banner", defaults.author_banner),
        ("github_url", defaults.github_url),
        ("email", defaults.email),
        ("icp", defaults.icp),
        ("comment_moderation", "false".into()),
        ("posts_per_page", "8".into()),
        ("hero_greeting", defaults.hero_greeting),
        ("hero_name", defaults.hero_name),
        ("hero_wave", defaults.hero_wave),
        ("hero_title", defaults.hero_title),
        ("hero_subtitle", defaults.hero_subtitle),
        ("hero_tagline", defaults.hero_tagline),
        ("hero_badge_line1", defaults.hero_badge_line1),
        ("hero_badge_line2", defaults.hero_badge_line2),
        ("hero_badge_en", defaults.hero_badge_en),
        ("hero_badge_image", defaults.hero_badge_image),
        ("contact_url", defaults.contact_url),
        ("blog_url", defaults.blog_url),
        ("source_url", defaults.source_url),
        ("storage_type", "local".into()),
        ("r2_endpoint", String::new()),
        ("r2_region", "auto".into()),
        ("r2_bucket", String::new()),
        ("r2_access_key_id", String::new()),
        ("r2_secret_access_key", String::new()),
        ("r2_public_base_url", String::new()),
        ("site_created_at", now.clone()),
    ];
    for (k, v) in pairs {
        conn.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES (?1, ?2)",
            params![k, v],
        )?;
    }

    if seed_demo {
        let project_count: i64 = conn.query_row("SELECT COUNT(*) FROM projects", [], |r| r.get(0))?;
        if project_count == 0 {
            let projects = [
                ("/icons/project-msxt.svg", "✦", "码上星途", "Rust + Vue 3.6 Vapor Mode 构建的个人博客系统，极简首页与安静阅读体验。", "查看详情", "/blog", 1),
                ("/icons/project-rust.svg", "🦀", "Axum Lite", "基于 Axum 与 SQLite 的轻量后端脚手架，开箱即用的鉴权、上传与 REST 接口。", "查看详情", "https://github.com", 2),
                ("/icons/project-vapor.svg", "⚡", "Vapor Lab", "Vue 3.6 Vapor Mode 组件实验集，探索无虚拟 DOM 的渲染性能与写法边界。", "查看详情", "https://github.com", 3),
            ];
            for (icon_url, icon_text, title, desc, link_text, link, order) in projects {
                conn.execute(
                    "INSERT INTO projects (icon_url, icon_text, title, description, link_text, link, sort_order, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![icon_url, icon_text, title, desc, link_text, link, order, now_rfc3339()],
                )?;
            }
        }

        let contact_count: i64 = conn.query_row("SELECT COUNT(*) FROM contacts", [], |r| r.get(0))?;
        if contact_count == 0 {
            let contacts = [
                ("邮箱", "mailto:hello@msxt.dev", "link"),
                ("微信", "msxt_dev", "text"),
                ("GitHub", "https://github.com", "link"),
            ];
            for (label, value, kind) in contacts {
                conn.execute(
                    "INSERT INTO contacts (label, value, type) VALUES (?1, ?2, ?3)",
                    params![label, value, kind],
                )?;
            }
        }
    }

    Ok(())
}

fn days_ago(days: i64) -> String {
    (Utc::now() - Duration::days(days)).to_rfc3339()
}

fn seed_posts(conn: &Connection) -> Result<()> {
    let mut cat_by_slug = std::collections::HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT id, slug FROM categories")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for r in rows {
            let (id, slug): (i64, String) = r?;
            cat_by_slug.insert(slug, id);
        }
    }
    let cat_ids: [Option<i64>; 5] = [
        None,
        cat_by_slug.get("rust").copied(),
        cat_by_slug.get("frontend").copied(),
        cat_by_slug.get("notes").copied(),
        cat_by_slug.get("life").copied(),
    ];

    let posts = [
        (
            "用 Rust 写博客后端：Axum + SQLite 的轻量实践",
            "rust-axum-sqlite-blog",
            1,
            r#"["Rust", "Axum", "SQLite"]"#,
            1,
            1286,
            96,
            2,
            r#"## 为什么选择 Rust 做博客后端

个人博客的后端往往不需要复杂的微服务架构，但它需要**启动快、部署简单、内存占用低**。Rust 配合 Axum 与嵌入式 SQLite，恰好能把这三点做到极致：一个独立二进制文件，加上一个 `.db` 文件，就是完整的生产环境。

## 技术选型

| 组件 | 用途 | 理由 |
| --- | --- | --- |
| Axum | HTTP 路由与提取器 | 类型安全、基于 Tokio，生态成熟 |
| rusqlite | SQLite 驱动 | bundled 模式免系统依赖 |
| Argon2 | 密码哈希 | 抗 GPU 暴力破解 |
| JWT | 管理端鉴权 | 无状态、便于前后端分离 |

## 路由设计

```rust
let app = Router::new()
    .route("/api/posts", get(list_posts))
    .route("/api/posts/{slug}", get(get_post))
    .route("/api/admin/posts", post(create_post))
    .with_state(state);
```

> 好的 API 设计不是把数据库表直接暴露出去，而是让前端只关心「需要展示什么」。

## 关于并发

SQLite 在 WAL 模式下支持多读单写。对个人博客来说，用一个 `Mutex<Connection>` 包住连接足够稳妥，既避免了连接池的复杂度，也轻松应对日常流量。

## 小结

用 Rust 写后端最大的感受是：编译器把大量运行时隐患提前暴露了出来。当你第一次让 `cargo build --release` 通过时，部署反而成了最轻松的一步。"#,
        ),
        (
            "Vue 3.6 Vapor Mode 初体验：告别虚拟 DOM 之后",
            "vue-36-vapor-mode-first-look",
            2,
            r#"["Vue 3.6", "Vapor Mode", "前端"]"#,
            1,
            2034,
            152,
            6,
            r#"## Vapor Mode 到底改变了什么

传统 Vue 组件在更新时，需要先生成 VNode 树，再通过 diff 找到最小变更集，最后落到真实 DOM。而 **Vapor Mode** 在编译阶段就把模板翻译成了「直接操作具体 DOM 节点」的命令式代码。

```vue
<script setup vapor lang="ts">
import { ref } from 'vue'
const count = ref(0)
</script>

<template>
  <button @click="count++">点击了 {{ count }} 次</button>
</template>
```

编译后不再出现 `createVNode` 与 `patch`，取而代之的是模板克隆与精确的 `setText` / `setAttribute`。

## 如何启用

全局 Vapor 应用只需要两步：

```ts
// vite.config.ts
export default defineConfig({
  plugins: [vue({ features: { vapor: true } })]
})

// main.ts
import { createVaporApp } from 'vue'
createVaporApp(App).mount('#app')
```

配合 `vue-router/experimental/vapor` 提供的 `RouterLink` 与 `RouterView`，整站都可以跑在 Vapor 渲染器上。

## 需要留意的限制

- 不支持 Options API，必须使用 `<script setup>`
- 无法使用 `v-memo`、`getCurrentInstance()` 与 `app.config.globalProperties`
- 第三方 VDOM 组件需要通过 `vaporInteropPlugin` 桥接

对新建的小型项目来说，这些限制几乎不构成阻碍；反过来，更小的产物与更少的运行时开销非常诱人。

> 新技术最好的试用场，就是一个自己维护的个人站点。"#,
        ),
        (
            "把 Markdown 渲染做成一件安静的事",
            "quiet-markdown-rendering",
            3,
            r#"["Markdown", "体验设计", "前端"]"#,
            0,
            846,
            61,
            12,
            r#"## 阅读体验是一种克制

博客的核心不是功能清单，而是**让读者愿意把一篇文章读完**。行高、字距、代码块的留白、引用块的边框，这些细节比任何动效都重要。

### 排版三原则

1. 正文行宽控制在 68～76 个字符之间
2. 段间距大于行间距，形成清晰的呼吸感
3. 代码字体比正文字体略小，并给予充足的内边距

```css
.prose {
  max-width: 72ch;
  line-height: 1.85;
  font-size: 1.02rem;
}
```

## 关于目录

长文自动提取 `h2` / `h3` 生成侧边目录，并在滚动时高亮当前章节。这个小功能不喧宾夺主，却能让技术长文的可读性提升一大截。

有时候，最好的交互是让人察觉不到交互的存在。"#,
        ),
        (
            "从零搭建个人站点的设计清单",
            "personal-site-design-checklist",
            3,
            r#"["设计", "架构", "清单"]"#,
            0,
            1120,
            74,
            19,
            r#"## 先想清楚，再动手

做个人博客最容易陷入的陷阱，是一上来就挑选框架、配色和字体，结果三个月后连第一篇文章都没写完。

### 我给自己列的清单

- [x] 文章用 Markdown 写，随时可迁移
- [x] 数据存在本地 SQLite，不依赖第三方服务
- [x] 支持分类、标签、归档与全文搜索
- [x] 移动端阅读体验不打折
- [ ] 自动部署流水线

## 信息架构

```
首页 ─┬─ 文章列表 / 详情
      ├─ 分类 & 标签
      ├─ 时间归档
      ├─ 关于我
      └─ 管理后台
```

结构越扁平，读者越容易找到想看的内容。

> 完成比完美更重要。先让站点跑起来，再慢慢打磨细节。"#,
        ),
        (
            "深夜调试记：一次异步任务泄漏的排查",
            "async-task-leak-debugging",
            1,
            r#"["Rust", "Tokio", "调试"]"#,
            0,
            1690,
            118,
            27,
            r#"## 现象

服务运行几天后内存缓慢上涨，监控曲线像一条不肯回头的山坡。日志里没有任何报错，请求延迟也一切正常。

## 排查过程

先用 `tokio-console` 观察任务数量，发现某个后台任务每秒都在新增，却没有对应退出。

```rust
loop {
    let msg = rx.recv().await;
    tokio::spawn(async move {
        handle(msg).await;
    });
}
```

问题出在 `rx` 关闭后，`recv()` 返回 `None`，但循环没有 `break`，于是立刻进入下一轮，疯狂 spawn 空任务。

## 修复

```rust
while let Some(msg) = rx.recv().await {
    tokio::spawn(async move { handle(msg).await });
}
```

一行改动，问题解决。

## 教训

异步代码里，**循环退出条件**和**资源生命周期**永远值得多检查一遍。编译器能帮你管住所有权，却管不住业务逻辑里的死循环。"#,
        ),
        (
            "写代码之余，读几本闲书",
            "books-beyond-code",
            4,
            r#"["阅读", "生活"]"#,
            0,
            620,
            43,
            38,
            r#"## 给自己留一点空白

长时间和编译器打交道之后，反而更愿意读一些「没有用」的书。它们不提供 API，也不解决 bug，却让人重新意识到世界的宽度。

最近读完的三本：

- 《人类简史》—— 换个尺度看历史与秩序
- 《置身事内》—— 理解经济运行背后的真实逻辑
- 《悉达多》—— 关于寻找与接纳的温柔寓言

> 阅读不是为了写更多代码，而是为了在放下键盘时，依然能感到生活饱满。

窗外在下雨，咖啡还热着。今天就这样吧。"#,
        ),
    ];

    let mut comment_seed: Vec<(i64, &str, &str, &str)> = Vec::new();

    for (idx, (title, slug, cat_id, tags, featured, views, likes, ago, content)) in
        posts.iter().enumerate()
    {
        let created = days_ago(*ago + 2);
        let published = days_ago(*ago);
        let summary = extract_summary(content, 120);
        let reading_time = estimate_reading_time(content);
        let resolved_cat = cat_ids.get(*cat_id as usize).copied().flatten();
        conn.execute(
            r#"INSERT INTO posts
               (title, slug, summary, content, cover_url, category_id, tags, status, featured,
                view_count, like_count, reading_time, published_at, created_at, updated_at)
               VALUES (?1, ?2, ?3, ?4, '', ?5, ?6, 'published', ?7, ?8, ?9, ?10, ?11, ?12, ?13)"#,
            params![
                title,
                slug,
                summary,
                content,
                resolved_cat,
                tags,
                featured,
                views,
                likes,
                reading_time,
                published,
                created,
                published
            ],
        )?;
        let post_id = conn.last_insert_rowid();
        if idx < 2 {
            comment_seed.push((post_id, "林间风", "lin@example.com", "写得很清晰，尤其是 Vapor Mode 编译产物的对比，看完马上想动手试试！"));
            comment_seed.push((post_id, "阿澈", "", "收藏了，期待后续能聊聊生产环境部署的经验～"));
        }
    }

    for (post_id, author, email, content) in comment_seed {
        conn.execute(
            "INSERT INTO comments (post_id, author, email, content, status, created_at) VALUES (?1, ?2, ?3, ?4, 'approved', ?5)",
            params![post_id, author, email, content, days_ago(1)],
        )?;
    }

    Ok(())
}

pub fn row_to_category(row: &Row<'_>) -> rusqlite::Result<Category> {
    let hidden: i64 = row.get("hidden")?;
    Ok(Category {
        id: row.get("id")?,
        name: row.get("name")?,
        slug: row.get("slug")?,
        parent_id: row.get("parent_id")?,
        hidden: hidden != 0,
        sort_order: row.get("sort_order")?,
        post_count: row.get("post_count")?,
        created_at: row.get("created_at")?,
    })
}

pub fn row_to_template(row: &Row<'_>) -> rusqlite::Result<crate::models::ArticleTemplate> {
    Ok(crate::models::ArticleTemplate {
        id: row.get("id")?,
        name: row.get("name")?,
        description: row.get("description")?,
        content: row.get("content")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn row_to_post(row: &Row<'_>) -> rusqlite::Result<Post> {
    let tags_raw: String = row.get("tags")?;
    let tags: Vec<String> = serde_json::from_str(&tags_raw).unwrap_or_default();
    let pinned: i64 = row.get("pinned")?;
    let featured: i64 = row.get("featured")?;
    Ok(Post {
        id: row.get("id")?,
        title: row.get("title")?,
        slug: row.get("slug")?,
        summary: row.get("summary")?,
        content: row.get("content")?,
        cover_url: row.get("cover_url")?,
        category_id: row.get("category_id")?,
        category_name: row.get("category_name")?,
        category_slug: row.get("category_slug")?,
        tags,
        status: row.get("status")?,
        pinned: pinned != 0,
        featured: featured != 0,
        view_count: row.get("view_count")?,
        like_count: row.get("like_count")?,
        reading_time: row.get("reading_time")?,
        published_at: row.get("published_at")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn row_to_post_summary(row: &Row<'_>) -> rusqlite::Result<PostSummary> {
    let tags_raw: String = row.get("tags")?;
    let tags: Vec<String> = serde_json::from_str(&tags_raw).unwrap_or_default();
    let pinned: i64 = row.get("pinned")?;
    let featured: i64 = row.get("featured")?;
    Ok(PostSummary {
        id: row.get("id")?,
        title: row.get("title")?,
        slug: row.get("slug")?,
        summary: row.get("summary")?,
        cover_url: row.get("cover_url")?,
        category_name: row.get("category_name")?,
        category_slug: row.get("category_slug")?,
        tags,
        status: row.get("status")?,
        pinned: pinned != 0,
        featured: featured != 0,
        view_count: row.get("view_count")?,
        like_count: row.get("like_count")?,
        reading_time: row.get("reading_time")?,
        published_at: row.get("published_at")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn row_to_comment(row: &Row<'_>) -> rusqlite::Result<Comment> {
    Ok(Comment {
        id: row.get("id")?,
        post_id: row.get("post_id")?,
        post_title: row.get("post_title")?,
        post_slug: row.get("post_slug")?,
        author: row.get("author")?,
        email: row.get("email")?,
        website: row.get::<_, Option<String>>("website")?.unwrap_or_default(),
        parent_id: row.get::<_, Option<i64>>("parent_id")?,
        like_count: row.get::<_, Option<i64>>("like_count")?.unwrap_or(0),
        device: row.get::<_, Option<String>>("device")?.unwrap_or_default(),
        content: row.get("content")?,
        status: row.get("status")?,
        created_at: row.get("created_at")?,
    })
}

pub fn settings_map(conn: &Connection) -> Result<std::collections::HashMap<String, String>> {
    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
    let mut map = std::collections::HashMap::new();
    for r in rows {
        let (k, v) = r?;
        map.insert(k, v);
    }
    Ok(map)
}

/// 从数据库读取权威账号状态（不依赖 JWT 里可能过期的标记）
pub fn load_auth_user(conn: &Connection, id: i64) -> Result<Option<AuthUser>> {
    let mut stmt = conn.prepare(
        "SELECT id, username, display_name, email, must_change_password FROM users WHERE id = ?1",
    )?;
    let row = stmt
        .query_row(params![id], |r| {
            let email: Option<String> = r.get(3)?;
            let must_change: i64 = r.get(4)?;
            Ok(AuthUser {
                id: r.get(0)?,
                username: r.get(1)?,
                display_name: r.get(2)?,
                must_change_password: must_change != 0,
                email_bound: email.as_deref().is_some_and(|e| !e.trim().is_empty()),
                email,
            })
        })
        .optional()?;
    Ok(row)
}

pub fn get_settings(conn: &Connection) -> Result<SiteSettings> {
    let map = settings_map(conn)?;
    let mut s = SiteSettings::default();
    if let Some(v) = map.get("site_title") { s.site_title = v.clone(); }
    if let Some(v) = map.get("site_subtitle") { s.site_subtitle = v.clone(); }
    if let Some(v) = map.get("author_name") { s.author_name = v.clone(); }
    if let Some(v) = map.get("author_bio") { s.author_bio = v.clone(); }
    if let Some(v) = map.get("author_avatar") { s.author_avatar = v.clone(); }
    if let Some(v) = map.get("author_banner") { s.author_banner = v.clone(); }
    if let Some(v) = map.get("github_url") { s.github_url = v.clone(); }
    if let Some(v) = map.get("email") { s.email = v.clone(); }
    if let Some(v) = map.get("icp") { s.icp = v.clone(); }
    if let Some(v) = map.get("comment_moderation") { s.comment_moderation = v == "true"; }
    if let Some(v) = map.get("posts_per_page") { s.posts_per_page = v.parse().unwrap_or(8); }
    if let Some(v) = map.get("hero_greeting") { s.hero_greeting = v.clone(); }
    if let Some(v) = map.get("hero_name") { s.hero_name = v.clone(); }
    if let Some(v) = map.get("hero_wave") { s.hero_wave = v.clone(); }
    if let Some(v) = map.get("hero_title") { s.hero_title = v.clone(); }
    if let Some(v) = map.get("hero_subtitle") { s.hero_subtitle = v.clone(); }
    if let Some(v) = map.get("hero_tagline") { s.hero_tagline = v.clone(); }
    if let Some(v) = map.get("hero_badge_line1") { s.hero_badge_line1 = v.clone(); }
    if let Some(v) = map.get("hero_badge_line2") { s.hero_badge_line2 = v.clone(); }
    if let Some(v) = map.get("hero_badge_en") { s.hero_badge_en = v.clone(); }
    if let Some(v) = map.get("hero_badge_image") { s.hero_badge_image = v.clone(); }
    if let Some(v) = map.get("contact_url") { s.contact_url = v.clone(); }
    if let Some(v) = map.get("blog_url") { s.blog_url = v.clone(); }
    if let Some(v) = map.get("source_url") { s.source_url = v.clone(); }
    if let Some(v) = map.get("storage_type") { s.storage_type = v.clone(); }
    if let Some(v) = map.get("site_created_at") { s.site_created_at = v.clone(); }
    Ok(s)
}

pub fn row_to_project(row: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get("id")?,
        icon_url: row.get("icon_url")?,
        icon_text: row.get("icon_text")?,
        title: row.get("title")?,
        description: row.get("description")?,
        link_text: row.get("link_text")?,
        link: row.get("link")?,
        sort_order: row.get("sort_order")?,
        created_at: row.get("created_at")?,
    })
}

pub fn row_to_contact(row: &Row<'_>) -> rusqlite::Result<Contact> {
    Ok(Contact {
        id: row.get("id")?,
        label: row.get("label")?,
        value: row.get("value")?,
        kind: row.get("type")?,
    })
}

pub fn unique_post_slug(conn: &Connection, desired: &str, exclude_id: Option<i64>) -> Result<String> {
    let mut slug = desired.to_string();
    let mut suffix = 2;
    loop {
        let exists: Option<i64> = conn
            .query_row(
                "SELECT id FROM posts WHERE slug = ?1",
                params![slug],
                |r| r.get(0),
            )
            .optional()?;
        match exists {
            None => return Ok(slug),
            Some(id) if exclude_id == Some(id) => return Ok(slug),
            _ => {
                slug = format!("{desired}-{suffix}");
                suffix += 1;
            }
        }
    }
}

pub fn unique_category_slug(conn: &Connection, desired: &str, exclude_id: Option<i64>) -> Result<String> {
    let mut slug = desired.to_string();
    let mut suffix = 2;
    loop {
        let exists: Option<i64> = conn
            .query_row(
                "SELECT id FROM categories WHERE slug = ?1",
                params![slug],
                |r| r.get(0),
            )
            .optional()?;
        match exists {
            None => return Ok(slug),
            Some(id) if exclude_id == Some(id) => return Ok(slug),
            _ => {
                slug = format!("{desired}-{suffix}");
                suffix += 1;
            }
        }
    }
}
