//! 进程内 TTL KV 缓存（基于 moka，等价于嵌入式 Redis 的 SET/GET/DEL/TTL）
//! 无需外部 Redis 进程，单文件 exe 即可运行；迁到 Cloudflare Workers 时
//! 对应替换为 KV（验证码/黑名单）+ Durable Objects（强一致原子限流）。

use moka::sync::Cache;
use std::time::Duration;

#[derive(Clone)]
pub struct TtlCache {
    inner: Cache<String, String>,
}

impl TtlCache {
    pub fn new(max_capacity: u64, ttl: Duration) -> Self {
        let inner = Cache::builder()
            .max_capacity(max_capacity)
            .time_to_live(ttl)
            .build();
        Self { inner }
    }

    /// SET key value
    pub fn set(&self, key: impl Into<String>, value: impl Into<String>) {
        self.inner.insert(key.into(), value.into());
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.inner.get(key)
    }

    /// GETDEL：读取并立即失效（验证码一次性消费）
    pub fn take(&self, key: &str) -> Option<String> {
        let value = self.inner.get(key);
        if value.is_some() {
            self.inner.invalidate(key);
        }
        value
    }

    pub fn del(&self, key: &str) {
        self.inner.invalidate(key);
    }

    pub fn exists(&self, key: &str) -> bool {
        self.inner.contains_key(key)
    }
}
