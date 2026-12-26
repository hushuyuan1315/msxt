//! R2 应用内预算。操作按 UTC 月计，存储跨月保留，云端账单以实际用量为准。
use crate::d1::{big_int, text};
use crate::security::{send_html_mail, AppError, AppState, ApiResult};
use chrono::Utc;
use serde_json::{json, Value};

/// 存储：免费 10 GB-month/月；按「当前对象总字节 ≤ 9 GB」硬拒绝（留 ~1 GB 安全垫）
pub const STORAGE_WARN: i64 = 8_000_000_000;      // 80% 预警
pub const STORAGE_HARD: i64 = 9_000_000_000;      // 90% 硬拒存
/// A 类操作（写/列）：免费 1,000,000/月
pub const CLASS_A_WARN: i64 = 800_000;
pub const CLASS_A_HARD: i64 = 900_000;
/// B 类操作（读）：免费 10,000,000/月
pub const CLASS_B_WARN: i64 = 8_000_000;
pub const CLASS_B_HARD: i64 = 9_000_000;

// 单条条件 UPSERT：先检查所有涉及资源再写，保证并发下不超预算
const RESERVE_SQL: &str = r#"
-- A single SQLite statement checks every requested resource before changing any row.
WITH delta(k, n, cap) AS (VALUES ('storage', ?1, ?2), (?3, ?4, ?5), (?6, ?7, ?8)),
budget AS MATERIALIZED (
  SELECT k, n, cap, q.value AS used FROM delta
  LEFT JOIN quota_counters q ON q.key = k WHERE n > 0
)
INSERT INTO quota_counters(key, value, updated_at)
SELECT k, n, ?9 FROM budget
WHERE NOT EXISTS (
  SELECT 1 FROM budget WHERE (k = 'storage' AND used IS NULL)
    OR (used IS NOT NULL AND (typeof(used) <> 'integer' OR used < 0))
    OR COALESCE(used, 0) > cap - n
)
ON CONFLICT(key) DO UPDATE SET value = value + excluded.value, updated_at = excluded.updated_at
RETURNING key, value
"#;

// 同一对象版本只释放一次，读 value 并写回 remaining 在同一语句内完成
const RELEASE_SQL: &str = r#"
WITH credit AS MATERIALIZED (
  SELECT value - ?2 AS remaining FROM quota_counters
  WHERE key = 'storage' AND value >= ?2
    AND NOT EXISTS (SELECT 1 FROM quota_counters WHERE key = ?1)
)
INSERT INTO quota_counters(key, value, updated_at)
SELECT 'storage', remaining, ?3 FROM credit
UNION ALL SELECT ?1, 1, ?3 FROM credit WHERE true
ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at
"#;

fn month() -> String {
    Utc::now().format("%Y-%m").to_string()
}

fn hour() -> String {
    Utc::now().format("%Y%m%d%H").to_string()
}

fn key(month: &str, name: &str) -> String {
    format!("{month}:{name}")
}

#[worker::send]
async fn get_counter(state: &AppState, key: &str) -> ApiResult<Option<i64>> {
    let row: Option<Value> = state.db.first(
        "SELECT value FROM quota_counters WHERE key = ?1", &[text(key)]
    ).await.map_err(|_| AppError::internal("额度数据库不可用"))?;
    row.map(|r| r["value"].as_i64().filter(|n| *n >= 0)
        .ok_or_else(|| AppError::internal("额度数据异常"))).transpose()
}

#[worker::send]
async fn set_flag(state: &AppState, key: &str) -> bool {
    let now = Utc::now().to_rfc3339();
    let res = state.db.run(
        "INSERT OR IGNORE INTO quota_counters (key, value, updated_at) VALUES (?1, 1, ?2)",
        &[text(key), text(&now)],
    ).await;
    res.ok()
        .and_then(|r| r.meta().ok().flatten().and_then(|m| m.changes))
        .unwrap_or(0) > 0
}

#[worker::send]
async fn admin_email(state: &AppState) -> Option<String> {
    let row: Value = state.db.first::<Value>(
        "SELECT email FROM users WHERE email IS NOT NULL AND email != '' ORDER BY id LIMIT 1",
        &[],
    ).await.ok().flatten()?;
    row.get("email").and_then(|v| v.as_str()).map(str::to_string)
}

#[worker::send]
async fn notify(state: &AppState, subject: &str, html: &str, text: &str) -> bool {
    if !state.mail_enabled() {
        return false;
    }
    let Some(to) = admin_email(state).await else { return false };
    send_html_mail(state, &to, subject, html, text).await.is_ok()
}

/// 发送限额告警（每档每月只发一次，避免刷邮箱）
#[worker::send]
pub async fn maybe_warn(state: &AppState, m: &str, storage: i64, class_a: i64, class_b: i64) {
    let checks: [(&str, i64, i64, &str, &str); 3] = [
        ("storage", storage, STORAGE_WARN, "R2 存储已达 80%", "已使用 8 GB / 免费 10 GB"),
        ("class_a", class_a, CLASS_A_WARN, "R2 A 类操作已达 80%", "已使用 80 万 / 免费 100 万次"),
        ("class_b", class_b, CLASS_B_WARN, "R2 B 类操作已达 80%", "已使用 800 万 / 免费 1000 万次"),
    ];
    for (name, used, warn_at, title, desc) in checks {
        if used >= warn_at {
            let flag = key(m, &format!("warn:{name}:80"));
            if set_flag(state, &flag).await {
                let _ = notify(
                    state,
                    &format!("码上星途 · {title}（提前预警）"),
                    &format!(
                        "<div style=\"font-family:sans-serif;padding:24px;background:#0f172a;color:#f8fafc;border-radius:12px\"><h2 style=\"color:#fbbf24\">⚠️ {title}</h2><p>{desc}。操作次数按 UTC 月重置，存储跨月保留。</p><p>为防扣费，达到硬阈值后系统将<b>直接拒绝写入/读取</b>，不会存入任何超出数据。</p><p style=\"color:#94a3b8;font-size:12px\">码上星途 · 免费额度硬保护</p></div>"
                    ),
                    &format!("{title}：{desc}。达到硬阈值后将自动拒绝，避免扣费。"),
                ).await;
            }
        }
    }
    // 95% 临界告警
    for (name, used, hard, label) in [
        ("storage", storage, STORAGE_HARD, "存储"),
        ("class_a", class_a, CLASS_A_HARD, "A 类操作"),
        ("class_b", class_b, CLASS_B_HARD, "B 类操作"),
    ] {
        if used >= (hard as f64 * 0.95) as i64 {
            let flag = key(m, &format!("warn:{name}:critical"));
            if set_flag(state, &flag).await {
                let _ = notify(
                    state,
                    &format!("码上星途 · {label}即将触达拒存阈值"),
                    &format!("<div style=\"font-family:sans-serif;padding:24px;background:#0f172a;color:#f8fafc;border-radius:12px\"><h2 style=\"color:#f87171\">🚨 {label}即将拒存</h2><p>请核对 R2 用量，超出预算的操作将被拒绝。</p></div>"),
                    &format!("{label}即将触达拒存阈值，请核对云端用量。"),
                ).await;
            }
        }
    }
}

/// 拒绝时发一次告警（每小时最多一封）
#[worker::send]
async fn notify_reject(state: &AppState, reason: &str) {
    let flag = format!("reject:{}", hour());
    if set_flag(state, &flag).await {
        let _ = notify(
            state,
            "码上星途 · 已拦截超额请求",
            &format!("<div style=\"font-family:sans-serif;padding:24px;background:#0f172a;color:#f8fafc;border-radius:12px\"><h2 style=\"color:#f87171\">🛡️ 已自动拦截超额操作</h2><p>原因：{reason}</p><p>已暂停本次操作，请核对云端实际用量。</p></div>"),
            &format!("已自动拦截超额请求：{reason}。"),
        ).await;
    }
}

/// 仅在成功预留后调用 R2。网络失败可能已落盘，保留预留直到对账。
#[worker::send]
pub async fn reserve(state: &AppState, bytes: i64, a: i64, b: i64) -> ApiResult<()> {
    if state.bucket.is_none() { return Err(AppError::bad("R2 未启用")); }
    let m = month();
    let ka = key(&m, "class_a");
    let kb = key(&m, "class_b");
    let rows: Vec<Value> = state.db.all(RESERVE_SQL, &[
        big_int(bytes), big_int(STORAGE_HARD), text(&ka), big_int(a), big_int(CLASS_A_HARD),
        text(&kb), big_int(b), big_int(CLASS_B_HARD), text(&Utc::now().to_rfc3339()),
    ]).await.map_err(|_| AppError::internal("无法预留额度，已暂停 R2 操作"))?;
    if rows.is_empty() {
        let msg = "R2 预算不足或存储尚未初始化，请核对用量";
        notify_reject(state, msg).await;
        return Err(AppError::quota_exceeded(msg));
    }
    let used = |k: &str, delta: i64| {
        if delta == 0 { return Ok(0); }
        rows.iter().find(|r| r["key"] == k)
            .and_then(|r| r["value"].as_i64())
            .filter(|n| *n >= delta)
            .ok_or_else(|| AppError::internal("额度预留结果不完整"))
    };
    maybe_warn(state, &m, used("storage", bytes)?, used(&ka, a)?, used(&kb, b)?).await;
    Ok(())
}

/// 同一对象版本最多释放一次。删除后若数据库失败，保留高估值供对账。
#[worker::send]
pub async fn release(state: &AppState, version: &str, bytes: i64) -> ApiResult<()> {
    if version.is_empty() || bytes <= 0 { return Ok(()); }
    let marker = format!("released:{version}");
    state.db.run(RELEASE_SQL, &[text(&marker), big_int(bytes), text(&Utc::now().to_rfc3339())])
        .await.map_err(|_| AppError::internal("对象已删除，请核对存储额度"))?;
    Ok(())
}

/// 后台展示当前计费周期用量与告警状态
#[worker::send]
pub async fn quota_status(state: &AppState) -> ApiResult<Value> {
    let m = month();
    let storage = get_counter(state, "storage").await?;
    let class_a = get_counter(state, &key(&m, "class_a")).await?.unwrap_or(0);
    let class_b = get_counter(state, &key(&m, "class_b")).await?.unwrap_or(0);
    let initialized = storage.is_some();
    let audited = get_counter(state, &key("audit", &m)).await? == Some(1);
    let storage = storage.unwrap_or(0);
    let pct = |used: i64, limit: i64| ((used as f64 / limit as f64) * 1000.0).round() / 10.0;
    Ok(json!({
        "month": m,
        "protected": initialized,
        "audited": audited,
        "mail_alerts": state.mail_enabled() && admin_email(state).await.is_some(),
        "storage": {
            "used_bytes": storage,
            "used_gb": (storage as f64 / 1_000_000_000.0 * 100.0).round() / 100.0,
            "free_gb": 10,
            "warn_bytes": STORAGE_WARN,
            "hard_bytes": STORAGE_HARD,
            "percent_of_free": pct(storage, 10_000_000_000),
        },
        "class_a": {
            "used": class_a, "free": 1_000_000, "warn": CLASS_A_WARN, "hard": CLASS_A_HARD,
            "percent_of_free": pct(class_a, 1_000_000),
        },
        "class_b": {
            "used": class_b, "free": 10_000_000, "warn": CLASS_B_WARN, "hard": CLASS_B_HARD,
            "percent_of_free": pct(class_b, 10_000_000),
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_below_free_limits() {
        assert!(STORAGE_WARN < STORAGE_HARD);
        assert!(STORAGE_HARD < 10_000_000_000);
        assert!(CLASS_A_WARN < CLASS_A_HARD && CLASS_A_HARD < 1_000_000);
        assert!(CLASS_B_WARN < CLASS_B_HARD && CLASS_B_HARD < 10_000_000);
    }
}
