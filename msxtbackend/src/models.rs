use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub slug: String,
    pub parent_id: Option<i64>,
    pub hidden: bool,
    pub sort_order: i64,
    pub post_count: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Post {
    pub id: i64,
    pub title: String,
    pub slug: String,
    pub summary: String,
    pub content: String,
    pub cover_url: String,
    pub category_id: Option<i64>,
    pub category_name: Option<String>,
    pub category_slug: Option<String>,
    pub tags: Vec<String>,
    pub status: String,
    pub pinned: bool,
    pub featured: bool,
    pub view_count: i64,
    pub like_count: i64,
    pub reading_time: i64,
    pub published_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostSummary {
    pub id: i64,
    pub title: String,
    pub slug: String,
    pub summary: String,
    pub cover_url: String,
    pub category_name: Option<String>,
    pub category_slug: Option<String>,
    pub tags: Vec<String>,
    pub status: String,
    pub pinned: bool,
    pub featured: bool,
    pub view_count: i64,
    pub like_count: i64,
    pub reading_time: i64,
    pub published_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Comment {
    pub id: i64,
    pub post_id: i64,
    pub post_title: Option<String>,
    pub post_slug: Option<String>,
    pub author: String,
    pub email: String,
    pub website: String,
    pub parent_id: Option<i64>,
    pub like_count: i64,
    pub device: String,
    pub content: String,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivePost {
    pub title: String,
    pub slug: String,
    pub published_at: Option<String>,
    pub category_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveGroup {
    pub year: String,
    pub month: String,
    pub label: String,
    pub count: i64,
    pub posts: Vec<ArchivePost>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Paged<T> {
    pub items: Vec<T>,
    pub total: i64,
    pub page: i64,
    pub page_size: i64,
    pub total_pages: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: i64,
    pub icon_url: String,
    pub icon_text: String,
    pub title: String,
    pub description: String,
    pub link_text: String,
    pub link: String,
    pub sort_order: i64,
    pub created_at: String,
}

#[derive(Debug, Deserialize)]
pub struct ProjectPayload {
    pub icon_url: Option<String>,
    pub icon_text: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub link_text: Option<String>,
    pub link: Option<String>,
    pub sort_order: Option<i64>,
}

/// 联系方式：纯粹的名称 + 内容，不含跳转链接或图标配置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Contact {
    pub id: i64,
    pub label: String,
    pub value: String,
    /// text（纯文本可复制）| link（可点击跳转）| image（图片/二维码，可放大）
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Deserialize)]
pub struct ContactPayload {
    pub label: String,
    pub value: String,
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteSettings {
    pub site_title: String,
    pub site_subtitle: String,
    pub author_name: String,
    pub author_bio: String,
    pub author_avatar: String,
    pub author_banner: String,
    pub github_url: String,
    pub email: String,
    pub icp: String,
    pub comment_moderation: bool,
    pub posts_per_page: i64,
    // 首页 Hero 与品牌文案（后台可编辑）
    pub hero_greeting: String,
    pub hero_name: String,
    pub hero_wave: String,
    pub hero_title: String,
    pub hero_subtitle: String,
    pub hero_tagline: String,
    pub hero_badge_line1: String,
    pub hero_badge_line2: String,
    pub hero_badge_en: String,
    pub hero_badge_image: String,
    pub contact_url: String,
    pub blog_url: String,
    pub source_url: String,
    pub storage_type: String,
    /// 站点真实初始化时间（只写入一次，用于页脚运行时长，绝不伪造）
    pub site_created_at: String,
}

impl Default for SiteSettings {
    fn default() -> Self {
        Self {
            site_title: "码上星途".into(),
            site_subtitle: "以代码为舟，驶向星途".into(),
            author_name: "星途".into(),
            author_bio: "在校攻城狮 · 热爱 Rust 与前端工程".into(),
            author_avatar: String::new(),
            author_banner: String::new(),
            github_url: "https://github.com".into(),
            email: String::new(),
            icp: String::new(),
            comment_moderation: false,
            posts_per_page: 8,
            hero_greeting: "Hi, I'm".into(),
            hero_name: "星途".into(),
            hero_wave: "👋".into(),
            hero_title: "An undergraduate student".into(),
            hero_subtitle: "studying computer science with a research focus on databases.".into(),
            hero_tagline: "以代码为舟，驶向星途。".into(),
            hero_badge_line1: "码上".into(),
            hero_badge_line2: "星途".into(),
            hero_badge_en: "CODE · ORBIT · JOURNEY".into(),
            hero_badge_image: String::new(),
            contact_url: String::new(),
            blog_url: "/blog".into(),
            source_url: "https://github.com".into(),
            storage_type: "local".into(),
            site_created_at: String::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
    pub captcha_id: String,
    pub captcha_code: String,
    pub turnstile_token: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuthUser {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    /// 仍在使用初始密码，需强制修改
    pub must_change_password: bool,
    /// 已绑定管理员邮箱（邮箱登录的前置条件）
    pub email_bound: bool,
    pub email: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PostPayload {
    pub title: String,
    pub slug: Option<String>,
    pub summary: Option<String>,
    pub content: String,
    pub cover_url: Option<String>,
    pub category_id: Option<i64>,
    pub tags: Option<Vec<String>>,
    pub status: Option<String>,
    pub pinned: Option<bool>,
    pub featured: Option<bool>,
    pub published_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CategoryPayload {
    pub name: String,
    pub slug: Option<String>,
    pub parent_id: Option<i64>,
    pub hidden: Option<bool>,
    pub sort_order: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct CommentPayload {
    pub author: String,
    pub email: Option<String>,
    pub website: Option<String>,
    pub parent_id: Option<i64>,
    pub device: Option<String>,
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct CommentLikePayload {
    pub liked: bool,
}

#[derive(Debug, Deserialize)]
pub struct ReactionPayload {
    pub emoji: String,
    pub liked: bool,
}

#[derive(Debug, Deserialize)]
pub struct UploadInitPayload {
    pub filename: String,
    pub total_size: u64,
    pub chunk_size: Option<u64>,
    pub sha256: String,
}

#[derive(Debug, Deserialize)]
pub struct CommentStatusPayload {
    pub status: String,
}

#[derive(Debug, Deserialize)]
pub struct SettingsPayload {
    pub site_title: Option<String>,
    pub site_subtitle: Option<String>,
    pub author_name: Option<String>,
    pub author_bio: Option<String>,
    pub author_avatar: Option<String>,
    pub author_banner: Option<String>,
    pub github_url: Option<String>,
    pub email: Option<String>,
    pub icp: Option<String>,
    pub comment_moderation: Option<bool>,
    pub posts_per_page: Option<i64>,
    pub hero_greeting: Option<String>,
    pub hero_name: Option<String>,
    pub hero_wave: Option<String>,
    pub hero_title: Option<String>,
    pub hero_subtitle: Option<String>,
    pub hero_tagline: Option<String>,
    pub hero_badge_line1: Option<String>,
    pub hero_badge_line2: Option<String>,
    pub hero_badge_en: Option<String>,
    pub hero_badge_image: Option<String>,
    pub contact_url: Option<String>,
    pub blog_url: Option<String>,
    pub source_url: Option<String>,
}

pub fn now_rfc3339() -> String {
    DateTime::<Utc>::from(std::time::SystemTime::now()).to_rfc3339()
}

pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in input.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if ch == '-' || ch == '_' || !ch.is_control() {
            if !last_dash && !out.is_empty() {
                out.push('-');
                last_dash = true;
            }
        }
    }
    let slug = out.trim_matches('-').to_string();
    if slug.is_empty() {
        format!("post-{}", uuid::Uuid::new_v4().simple())
    } else {
        slug
    }
}

pub fn estimate_reading_time(content: &str) -> i64 {
    let chars = content.chars().count() as i64;
    let code_lines = content.lines().filter(|l| l.starts_with("```")).count() as i64;
    ((chars / 350) + code_lines / 2).clamp(1, 120)
}

pub fn extract_summary(content: &str, max_chars: usize) -> String {
    let clean: String = content
        .lines()
        .filter(|line| {
            let t = line.trim();
            !t.is_empty()
                && !t.starts_with("```")
                && !t.starts_with('#')
                && !t.starts_with("![")
                && !t.starts_with(">")
                && !t.starts_with("|")
        })
        .map(|line| {
            let mut s = line.to_string();
            for token in ["**", "*", "`", "[", "]", "(", ")"] {
                s = s.replace(token, "");
            }
            s
        })
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = clean.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let end = trimmed
            .char_indices()
            .nth(max_chars)
            .map(|(i, _)| i)
            .unwrap_or(trimmed.len());
        format!("{}…", trimmed[..end].trim())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArticleTemplate {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub content: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
pub struct TemplatePayload {
    pub name: String,
    pub description: Option<String>,
    pub content: Option<String>,
}
