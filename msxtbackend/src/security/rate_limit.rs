//! 服务端防刷：滑动窗口计数 + 连续失败指数退避封禁
//! 所有判定均发生在进程内，攻击者绕过前端 JS 直接发请求同样会被拦截。

use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Bucket {
    hits: VecDeque<Instant>,
    failures: u32,
    blocked_until: Option<Instant>,
}

#[derive(Default)]
pub struct RateLimiter {
    inner: Mutex<HashMap<String, Bucket>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// 检查滑动窗口与封禁状态；Ok(()) 表示放行并记录本次命中，Err(retry_after_secs) 表示拒绝
    pub fn check(&self, key: &str, max_hits: usize, window_secs: u64) -> Result<(), u64> {
        let now = Instant::now();
        let window = Duration::from_secs(window_secs.max(1));
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());

        if map.len() > 20_000 {
            map.retain(|_, b| {
                b.blocked_until.is_some_and(|t| t > now)
                    || b.hits.back().is_some_and(|t| now.duration_since(*t) < Duration::from_secs(3600))
            });
        }

        let bucket = map.entry(key.to_string()).or_default();
        if let Some(until) = bucket.blocked_until {
            if until > now {
                return Err(until.duration_since(now).as_secs().max(1));
            }
            bucket.blocked_until = None;
            bucket.failures = 0;
        }
        while let Some(front) = bucket.hits.front() {
            if now.duration_since(*front) >= window {
                bucket.hits.pop_front();
            } else {
                break;
            }
        }
        if bucket.hits.len() >= max_hits {
            let retry = bucket
                .hits
                .front()
                .map(|t| window.saturating_sub(now.duration_since(*t)).as_secs().max(1))
                .unwrap_or(window_secs);
            return Err(retry);
        }
        bucket.hits.push_back(now);
        Ok(())
    }

    /// 认证失败时调用：3/5/8 次分别触发 60s / 300s / 1800s 退避封禁
    pub fn record_failure(&self, key: &str) -> u32 {
        let now = Instant::now();
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let bucket = map.entry(key.to_string()).or_default();
        bucket.failures = bucket.failures.saturating_add(1);
        let ban_secs = match bucket.failures {
            3 => Some(60),
            5 => Some(300),
            n if n >= 8 => Some(1800),
            _ => None,
        };
        if let Some(secs) = ban_secs {
            bucket.blocked_until = Some(now + Duration::from_secs(secs));
        }
        bucket.failures
    }

    pub fn record_success(&self, key: &str) {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(bucket) = map.get_mut(key) {
            bucket.failures = 0;
            bucket.blocked_until = None;
        }
    }

    /// 管理员解锁时清除登录相关的退避封禁（保留正常滑动窗口频率限制）
    pub fn reset_login_failures(&self) {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for (key, bucket) in map.iter_mut() {
            if key.starts_with("login:") || key.starts_with("emlogin:") {
                bucket.failures = 0;
                bucket.blocked_until = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliding_window_and_exponential_backoff() {
        let l = RateLimiter::new();
        for _ in 0..3 {
            assert!(l.check("login:ip:1.2.3.4", 5, 60).is_ok());
        }
        assert!(l.check("login:ip:1.2.3.4", 5, 60).is_ok());
        assert!(l.check("login:ip:1.2.3.4", 5, 60).is_ok());
        assert!(l.check("login:ip:1.2.3.4", 5, 60).is_err());
        assert!(l.check("login:ip:9.9.9.9", 5, 60).is_ok());

        for _ in 0..2 {
            l.record_failure("login:ip:5.6.7.8");
        }
        assert!(l.check("login:ip:5.6.7.8", 100, 60).is_ok());
        l.record_failure("login:ip:5.6.7.8"); // 第 3 次 -> 封禁 60s
        assert!(l.check("login:ip:5.6.7.8", 100, 60).is_err());
        l.record_success("login:ip:5.6.7.8");
        assert!(l.check("login:ip:5.6.7.8", 100, 60).is_ok());
    }
}
