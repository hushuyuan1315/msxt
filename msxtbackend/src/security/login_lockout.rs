//! 密码登录失败锁定状态机（服务端强制，绕过前端同样生效）。
//!
//! 规则：
//! - 连续 5 次密码错误 -> 5 小时内禁止再次尝试密码登录；
//! - 连续 7 次密码错误 -> 永久硬锁，禁止密码登录，需管理员解锁令牌或绑定邮箱带外登录恢复。
//!
//! 防账号 DoS 的关键：失败计数的 scope = `IP + 用户名`，而不是全局按用户名。
//! 攻击者无法用自己的 IP 把管理员账号刷成硬锁，只会锁住他自己到该账号的尝试；
//! 管理员仍可从自己的网络正常登录，并可用 ADMIN_UNLOCK_TOKEN 清除全部锁定记录。
//!
//! 状态持久化在 SQLite/D1 的 login_lockouts 表，重启与 CF 多实例间共享。

use crate::error::Result;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

pub const SOFT_FAILURES: u32 = 5;
pub const SOFT_LOCK_SECS: i64 = 5 * 3600;
pub const HARD_FAILURES: u32 = 7;
/// 超过该时间没有新的失败则重置连续失败计数，避免隔几天累计触发硬锁
const FAILURE_WINDOW_SECS: i64 = 24 * 3600;

#[derive(Debug, PartialEq, Eq)]
pub enum LockState {
    Ok,
    TempLocked(i64),
    HardLocked,
}

#[derive(Debug, Default)]
struct Record {
    failures: u32,
    locked_until: Option<i64>,
    hard_locked: bool,
    updated_at: i64,
}

fn now_secs() -> i64 {
    Utc::now().timestamp()
}

pub fn scope(ip: &str, username: &str) -> String {
    format!("{}|{}", ip, username.trim().to_lowercase())
}

/// 把秒数格式化成易读文案（5 小时 -> "5 小时"）
pub fn human_duration(secs: i64) -> String {
    let secs = secs.max(1);
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    if hours > 0 {
        if minutes > 0 {
            format!("{hours} 小时 {minutes} 分钟")
        } else {
            format!("{hours} 小时")
        }
    } else if minutes > 0 {
        format!("{minutes} 分钟")
    } else {
        format!("{secs} 秒")
    }
}

fn load(conn: &Connection, key: &str) -> Result<Option<Record>> {
    Ok(conn
        .query_row(
            "SELECT failures, locked_until, hard_locked, updated_at \
             FROM login_lockouts WHERE scope = ?1",
            params![key],
            |r| {
                Ok(Record {
                    failures: r.get(0)?,
                    locked_until: r.get(1)?,
                    hard_locked: r.get(2)?,
                    updated_at: r.get(3)?,
                })
            },
        )
        .optional()?)
}

pub fn check(conn: &Connection, key: &str) -> Result<LockState> {
    let now = now_secs();
    let Some(rec) = load(conn, key)? else {
        return Ok(LockState::Ok);
    };
    if rec.hard_locked {
        return Ok(LockState::HardLocked);
    }
    if let Some(until) = rec.locked_until {
        if until > now {
            return Ok(LockState::TempLocked(until - now));
        }
    }
    Ok(LockState::Ok)
}

/// 记录一次密码错误，返回当前锁定状态
pub fn record_failure(conn: &Connection, key: &str) -> Result<LockState> {
    let now = now_secs();
    let mut rec = load(conn, key)?.unwrap_or_default();
    if now.saturating_sub(rec.updated_at) > FAILURE_WINDOW_SECS {
        rec = Record::default();
    }
    rec.failures = rec.failures.saturating_add(1);
    rec.updated_at = now;

    if rec.failures >= HARD_FAILURES {
        rec.hard_locked = true;
        rec.locked_until = None;
    } else if rec.failures == SOFT_FAILURES {
        rec.locked_until = Some(now + SOFT_LOCK_SECS);
    } else if rec.locked_until.is_some_and(|until| until <= now) {
        rec.locked_until = None;
    }

    conn.execute(
        "INSERT INTO login_lockouts (scope, failures, locked_until, hard_locked, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT(scope) DO UPDATE SET \
           failures = excluded.failures, \
           locked_until = excluded.locked_until, \
           hard_locked = excluded.hard_locked, \
           updated_at = excluded.updated_at",
        params![key, rec.failures, rec.locked_until, rec.hard_locked, rec.updated_at],
    )?;

    if rec.hard_locked {
        Ok(LockState::HardLocked)
    } else if let Some(until) = rec.locked_until {
        Ok(LockState::TempLocked(until - now))
    } else {
        Ok(LockState::Ok)
    }
}

pub fn record_success(conn: &Connection, key: &str) -> Result<()> {
    conn.execute("DELETE FROM login_lockouts WHERE scope = ?1", params![key])?;
    Ok(())
}

/// 管理员解锁：清空全部密码失败与锁定记录
pub fn unlock_all(conn: &Connection) -> Result<usize> {
    Ok(conn.execute("DELETE FROM login_lockouts", [])?)
}

/// 常量时间字符串比较，防止通过响应时间侧信道猜测解锁令牌
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let x = a.as_bytes();
    let y = b.as_bytes();
    if x.len() != y.len() {
        return false;
    }
    let mut diff = 0u8;
    for (l, r) in x.iter().zip(y.iter()) {
        diff |= l ^ r;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_db;

    #[test]
    fn five_failures_lock_five_hours_and_seven_hard_lock() {
        let conn = init_db(":memory:").unwrap();
        let key = scope("1.2.3.4", "ADMIN");
        assert_eq!(scope("1.2.3.4", "admin"), key, "用户名应大小写不敏感");

        for _ in 0..4 {
            assert_eq!(record_failure(&conn, &key).unwrap(), LockState::Ok);
            assert_eq!(check(&conn, &key).unwrap(), LockState::Ok);
        }
        match record_failure(&conn, &key).unwrap() {
            LockState::TempLocked(secs) => {
                assert!((secs - SOFT_LOCK_SECS).abs() <= 2);
                assert_eq!(human_duration(secs), "5 小时");
            }
            other => panic!("第 5 次应触发 5 小时锁定，实际 {other:?}"),
        }
        assert!(matches!(check(&conn, &key).unwrap(), LockState::TempLocked(_)));

        // 另一台机器/另一个用户名不受影响（防账号 DoS）
        let other = scope("9.9.9.9", "admin");
        assert_eq!(check(&conn, &other).unwrap(), LockState::Ok);
        assert_eq!(record_failure(&conn, &other).unwrap(), LockState::Ok);

        // 第 6 次仍在临时锁定期内；第 7 次硬锁
        assert!(matches!(record_failure(&conn, &key).unwrap(), LockState::TempLocked(_)));
        assert_eq!(record_failure(&conn, &key).unwrap(), LockState::HardLocked);
        assert_eq!(check(&conn, &key).unwrap(), LockState::HardLocked);

        // 管理员解锁后恢复，且不影响另一条尚可尝试的记录
        assert_eq!(unlock_all(&conn).unwrap(), 2);
        assert_eq!(check(&conn, &key).unwrap(), LockState::Ok);

        assert!(constant_time_eq("abc123", "abc123"));
        assert!(!constant_time_eq("abc123", "abc124"));
        assert!(!constant_time_eq("abc123", "abc1234"));
    }

    #[test]
    fn success_clears_only_its_own_scope() {
        let conn = init_db(":memory:").unwrap();
        let a = scope("1.1.1.1", "admin");
        let b = scope("2.2.2.2", "admin");
        for _ in 0..2 {
            record_failure(&conn, &a).unwrap();
            record_failure(&conn, &b).unwrap();
        }
        record_success(&conn, &a).unwrap();
        let a_rec: Option<i64> = conn
            .query_row("SELECT failures FROM login_lockouts WHERE scope = ?1", params![a], |r| r.get(0))
            .optional()
            .unwrap();
        assert!(a_rec.is_none());
        let b_rec: i64 = conn
            .query_row("SELECT failures FROM login_lockouts WHERE scope = ?1", params![b], |r| r.get(0))
            .unwrap();
        assert_eq!(b_rec, 2);
    }
}
