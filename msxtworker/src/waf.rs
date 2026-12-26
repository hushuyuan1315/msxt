//! 边缘安全补充：扫描路径拦截 + 异常流量邮件告警。
//! 与 Cloudflare 免费 WAF（5 条自定义规则 + 1 条限速规则 + 免费托管规则集 + 无限 DDoS 防护）形成双层防线。

use crate::d1::text;
use crate::security::{send_html_mail, AppError, AppState, ApiResult};
use chrono::Utc;
use serde_json::Value;

const PROBE_MARKERS: [&str; 24] = [
    "/wp-admin", "/wp-login.php", "/wp-content", "/wp-includes", "/xmlrpc.php",
    "/.env", "/phpmyadmin", "/pma/", "/adminer.php", "/config.php",
    "/.git/", "/.svn/", "/.hg/", "/actuator", "/solr/", "/cgi-bin/",
    "/etc/passwd", "/shell.php", "/eval-stdin.php", "/vendor/phpunit",
    "/server-status", "/telescope", "/_ignition", "/console",
];

pub fn is_probe_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    PROBE_MARKERS.iter().any(|m| lower.contains(m))
        || lower.ends_with(".sql")
        || lower.ends_with(".bak")
        || lower.ends_with(".old")
}

fn hour() -> String {
    Utc::now().format("%Y%m%d%H").to_string()
}

#[worker::send]
pub async fn check_probe(state: &AppState, path: &str, ip: &str) -> ApiResult<()> {
    if !is_probe_path(path) {
        return Ok(());
    }
    let h = hour();
    let counter_key = format!("probe:{h}");
    let flag_key = format!("probe_mail:{h}");
    let now = Utc::now().to_rfc3339();

    // 计数：异常探测次数
    let _ = state.db.run(
        "INSERT INTO quota_counters (key, value, updated_at) VALUES (?1, 1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = value + 1, updated_at = ?2",
        &[text(&counter_key), text(&now)],
    ).await;

    // 每小时最多发一封异常告警邮件（首次探测或 50 次以上）
    let row: Option<Value> = state.db.first(
        "SELECT value FROM quota_counters WHERE key = ?1",
        &[text(&counter_key)],
    ).await.ok().flatten();
    let hits = row.as_ref().and_then(|r| r.get("value")).and_then(|v| v.as_i64()).unwrap_or(0);
    if (hits == 1 || hits == 50) && state.mail_enabled() {
        let sent: Option<Value> = state.db.first(
            "SELECT value FROM quota_counters WHERE key = ?1",
            &[text(&flag_key)],
        ).await.ok().flatten();
        if sent.and_then(|r| r.get("value").and_then(|v| v.as_i64())).unwrap_or(0) == 0 {
            let _ = state.db.run(
                "INSERT OR IGNORE INTO quota_counters (key, value, updated_at) VALUES (?1, 1, ?2)",
                &[text(&flag_key), text(&now)],
            ).await;
            let admin: Option<Value> = state.db.first(
                "SELECT email FROM users WHERE email IS NOT NULL AND email != '' ORDER BY id LIMIT 1",
                &[],
            ).await.ok().flatten();
            if let Some(to) = admin.and_then(|r| r.get("email").and_then(|v| v.as_str()).map(str::to_string)) {
                let _ = send_html_mail(
                    state,
                    &to,
                    "码上星途 · 安全告警：检测到异常扫描",
                    &format!(
                        "<div style=\"font-family:sans-serif;padding:24px;background:#0f172a;color:#f8fafc;border-radius:12px\"><h2 style=\"color:#f87171\">🛡️ 异常扫描已被拦截</h2><p>路径：<code>{path}</code></p><p>来源 IP：<code>{ip}</code>，本小时累计 {hits} 次。</p><p>请求在边缘被直接拒绝，未写入博客内容、未触发 R2 操作；仅消耗少量 Worker/D1 免费额度。</p></div>"
                    ),
                    &format!("异常扫描被拦截：路径 {path}，IP {ip}，本小时累计 {hits} 次；未写入博客内容、未触发 R2 操作，仍在免费额度内。"),
                ).await;
            }
        }
    }
    Err(AppError::forbidden("请求被安全策略拦截"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_common_scanner_paths() {
        for p in ["/wp-admin/", "/wp-login.php", "/.env", "/xmlrpc.php", "/phpmyadmin/index.php", "/backup.sql"] {
            assert!(is_probe_path(p), "{p} should be blocked");
        }
        for p in ["/", "/blog/post/rust", "/api/media/file?name=demo.png", "/api/posts"] {
            assert!(!is_probe_path(p), "{p} should be allowed");
        }
    }
}
