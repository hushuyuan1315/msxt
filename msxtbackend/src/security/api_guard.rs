//! API 来源校验 + 分层防刷中间件。
//!
//! 目标：挡住跨站调用与洪水请求，同时绝不误伤正常浏览/后台操作。
//!
//! 1. Origin 白名单：浏览器发出的非 GET/HEAD 请求必须来自前端域名（或同源站点）；
//! 2. 管理接口自定义头 `X-MSXT-Client: web`：拦住跨站简单表单/脚本 CSRF；
//! 3. 分档滑动窗口限流（按 IP 隔离）：静态资源完全不经过本中间件；
//!    公开读 120/分钟、公开写 30/分钟、管理接口 90/分钟，均为正常操作峰值的数倍余量。
//!
//! 安全边界说明：Origin 与自定义头**不是绝对安全**——curl/服务端可伪造这些头。
//! 它们的作用是抬高攻击门槛、防 CSRF 与跨站滥用；真正的身份与防刷防线仍是
//! 预编译 SQL、JWT、密码/邮箱验证码、服务端限流、Turnstile 与 CF 边缘 WAF。

use crate::{error::AppError, security::client_ip, state::AppState};
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::net::SocketAddr;

pub const CLIENT_HEADER: &str = "x-msxt-client";
pub const CLIENT_VALUE: &str = "web";
pub const UNLOCK_HEADER: &str = "x-unlock-token";

#[derive(Clone, Debug)]
pub struct OriginPolicy {
    allowed: Vec<String>,
    allow_no_origin: bool,
}

impl OriginPolicy {
    pub fn new(allowed: Vec<String>, allow_no_origin: bool) -> Self {
        Self {
            allowed,
            allow_no_origin,
        }
    }

    pub fn from_env() -> Self {
        let mut allowed: Vec<String> = std::env::var("ALLOWED_ORIGINS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let is_local_default = allowed.is_empty();
        if is_local_default {
            // 本地开发默认白名单；生产请在 CF Variables 设置 ALLOWED_ORIGINS
            allowed = vec![
                "http://localhost:5173".into(),
                "http://127.0.0.1:5173".into(),
                "http://localhost:3001".into(),
                "http://127.0.0.1:3001".into(),
            ];
        }
        // 生产配置白名单后默认拒绝无 Origin 的请求；本地开发允许 curl 自测
        let allow_no_origin = is_local_default || std::env::var("ALLOW_NO_ORIGIN").as_deref() == Ok("1");
        Self::new(allowed, allow_no_origin)
    }

    pub fn cors_values(&self) -> Vec<HeaderValue> {
        self.allowed
            .iter()
            .filter_map(|o| HeaderValue::from_str(o).ok())
            .collect()
    }

    /// 允许白名单域名，以及与当前 Host + Scheme 完全同源的 Origin（生产同域部署无需额外配置）
    pub fn allows(&self, origin: &str, headers: &HeaderMap) -> bool {
        if self.allowed.iter().any(|o| o == origin) {
            return true;
        }
        let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
            return false;
        };
        let scheme = request_scheme(headers);
        origin == format!("{scheme}://{host}")
    }
}

fn request_scheme(headers: &HeaderMap) -> &'static str {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .map(|p| if p.eq_ignore_ascii_case("https") { "https" } else { "http" })
        .unwrap_or("http")
}

fn reject(status: StatusCode, msg: &str) -> Response {
    (status, Json(json!({ "error": msg }))).into_response()
}

fn limited(secs: u64) -> Response {
    AppError::rate_limited(secs).into_response()
}

pub async fn api_guard(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    if req.method() == Method::OPTIONS {
        return next.run(req).await;
    }

    let method = req.method().clone();
    // 中间件挂在 nest("/api", ...) 内层，URI 已剥离 /api 前缀，这里统一归一化
    let raw_path = req.uri().path();
    let path = raw_path.strip_prefix("/api").unwrap_or(raw_path);
    let headers = req.headers().clone();
    let ip = client_ip(&headers, Some(ConnectInfo(peer)));
    let limiter = &state.security.limiter;
    let policy = &state.security.origin_policy;

    // 1) 写操作必须带合法 Origin（浏览器同源 POST/PUT/PATCH/DELETE 都会携带）
    if !matches!(method, Method::GET | Method::HEAD) {
        match headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
            Some(origin) if policy.allows(origin, &headers) => {}
            Some(_) => return reject(StatusCode::FORBIDDEN, "请求来源不被允许"),
            None if policy.allow_no_origin => {}
            None => return reject(StatusCode::FORBIDDEN, "缺少允许的请求来源 Origin"),
        }
    }

    // 2) 后台接口额外要求自定义头，阻止跨站简单请求
    let is_admin = path.starts_with("/admin/")
        || (path == "/settings" && method != Method::GET);
    if is_admin
        && headers
            .get(CLIENT_HEADER)
            .and_then(|v| v.to_str().ok())
            != Some(CLIENT_VALUE)
    {
        return reject(StatusCode::FORBIDDEN, "请求缺少可信客户端标识");
    }

    // 3) 分档限流：认证/验证码接口已有更严格的专用规则，这里只设兜底上限
    let (key, max_hits, window) = if path.starts_with("/auth/") {
        (format!("api:auth:{ip}"), 60usize, 60u64)
    } else if path == "/admin/upload/chunk" {
        // 分片上传单文件可达 48 个请求，独立更高配额；仍需 JWT + Origin + 自定义头
        (format!("api:chunk:{ip}"), 600usize, 60u64)
    } else if is_admin {
        (format!("api:admin:{ip}"), 90, 60)
    } else if matches!(method, Method::GET | Method::HEAD) {
        (format!("api:read:{ip}"), 120, 60)
    } else {
        (format!("api:write:{ip}"), 30, 60)
    };
    if let Err(secs) = limiter.check(&key, max_hits, window) {
        return limited(secs);
    }

    next.run(req).await
}

/// 本地维护接口专用守卫：只认 TCP 对端真实 IP 为回环地址的连接。
/// 不读取 X-Forwarded-For 等可伪造请求头；即使误把服务暴露到非回环网卡也会拒绝。
pub async fn local_only_guard(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    if !peer.ip().is_loopback() {
        return reject(StatusCode::FORBIDDEN, "维护接口仅允许本机回环调用");
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(origin: Option<&str>, client: bool, host: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_str(host).unwrap());
        h.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        if let Some(o) = origin {
            h.insert(header::ORIGIN, HeaderValue::from_str(o).unwrap());
        }
        if client {
            h.insert(
                header::HeaderName::from_static(CLIENT_HEADER),
                HeaderValue::from_static(CLIENT_VALUE),
            );
        }
        h
    }

    #[test]
    fn origin_whitelist_and_same_origin() {
        let policy = OriginPolicy::new(vec!["https://blog.example.com".into()], false);
        let h = headers(None, false, "msxt.example.com");
        assert!(policy.allows("https://blog.example.com", &h));
        assert!(policy.allows("https://msxt.example.com", &h));
        assert!(!policy.allows("https://evil.example.com", &h));
        assert!(!policy.allows("http://msxt.example.com", &h));
    }

    #[tokio::test]
    async fn guard_blocks_bad_origins_without_hurting_normal_admin_usage() {
        use crate::{db::init_db, security::Security};
        use axum::{routing::{get, post}, Router};
        use std::sync::{Arc, Mutex};
        use tower::ServiceExt;

        let mut security = Security::from_env_with_secret("test-secret");
        security.origin_policy = OriginPolicy::new(vec!["http://localhost:5173".into()], false);
        let state = AppState {
            db: Arc::new(Mutex::new(init_db(":memory:").unwrap())),
            jwt_secret: "test-secret".into(),
            security,
        };
        let app = Router::new()
            .route("/api/admin/posts", get(|| async { "ok" }))
            .route("/api/auth/login", post(|| async { "ok" }))
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                api_guard,
            ))
            .with_state(state);

        let req = |method: Method, uri: &str, origin: Option<&str>, client: bool| {
            let mut b = axum::http::Request::builder()
                .method(method)
                .uri(uri)
                .header(header::HOST, "localhost:3001")
                .extension(axum::extract::ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 54321))));
            if let Some(o) = origin {
                b = b.header(header::ORIGIN, o);
            }
            if client {
                b = b.header(CLIENT_HEADER, CLIENT_VALUE);
            }
            b.body(axum::body::Body::empty()).unwrap()
        };

        // 管理接口缺少可信客户端标识 -> 403
        let r = app.clone().oneshot(req(Method::GET, "/api/admin/posts", None, false)).await.unwrap();
        assert_eq!(r.status(), StatusCode::FORBIDDEN);

        // 正常管理操作：连续 80 次全部放行，不误伤
        for _ in 0..80 {
            let r = app.clone().oneshot(req(Method::GET, "/api/admin/posts", None, true)).await.unwrap();
            assert_eq!(r.status(), StatusCode::OK);
        }
        // 超过 90 次/分钟才触发 429
        let mut got_429 = false;
        for _ in 0..15 {
            let r = app.clone().oneshot(req(Method::GET, "/api/admin/posts", None, true)).await.unwrap();
            if r.status() == StatusCode::TOO_MANY_REQUESTS {
                assert!(r.headers().contains_key(header::RETRY_AFTER));
                got_429 = true;
                break;
            }
        }
        assert!(got_429, "异常洪水应触发 429 + Retry-After");

        // 非法来源写请求 -> 403；白名单来源 -> 放行
        let r = app.clone().oneshot(req(Method::POST, "/api/auth/login", Some("https://evil.com"), true)).await.unwrap();
        assert_eq!(r.status(), StatusCode::FORBIDDEN);
        let r = app.clone().oneshot(req(Method::POST, "/api/auth/login", Some("http://localhost:5173"), true)).await.unwrap();
        assert_eq!(r.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn local_only_guard_rejects_non_loopback_even_with_spoofed_headers() {
        use axum::{routing::post, Router};
        use tower::ServiceExt;

        let app = Router::new()
            .route("/admin/unlock", post(|| async { "ok" }))
            .layer(axum::middleware::from_fn(local_only_guard));
        let make = |ip: [u8; 4]| {
            axum::http::Request::builder()
                .method(Method::POST)
                .uri("/admin/unlock")
                .header("x-forwarded-for", "127.0.0.1")
                .extension(ConnectInfo(SocketAddr::from((ip, 54321))))
                .body(axum::body::Body::empty())
                .unwrap()
        };
        assert_eq!(app.clone().oneshot(make([127, 0, 0, 1])).await.unwrap().status(), StatusCode::OK);
        assert_eq!(app.clone().oneshot(make([192, 168, 1, 8])).await.unwrap().status(), StatusCode::FORBIDDEN);
    }
}
