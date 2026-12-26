use axum::{
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

#[derive(Debug)]
pub enum AppError {
    BadRequest(String),
    Unauthorized(String),
    Forbidden(String),
    NotFound(String),
    TooManyRequests(String, u64),
    Locked(String),
    Internal(String),
}

impl AppError {
    fn status(&self) -> StatusCode {
        match self {
            AppError::BadRequest(_) => StatusCode::BAD_REQUEST,
            AppError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            AppError::Forbidden(_) => StatusCode::FORBIDDEN,
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            AppError::TooManyRequests(_, _) => StatusCode::TOO_MANY_REQUESTS,
            AppError::Locked(_) => StatusCode::LOCKED,
            AppError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn message(&self) -> &str {
        match self {
            AppError::BadRequest(m)
            | AppError::Unauthorized(m)
            | AppError::Forbidden(m)
            | AppError::NotFound(m)
            | AppError::TooManyRequests(m, _)
            | AppError::Locked(m)
            | AppError::Internal(m) => m,
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for AppError {}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        tracing::error!("io error: {err}");
        AppError::Internal("文件读写失败".into())
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        match err {
            rusqlite::Error::QueryReturnedNoRows => AppError::NotFound("资源不存在".into()),
            _ => {
                tracing::error!("database error: {err}");
                AppError::Internal("数据库操作失败".into())
            }
        }
    }
}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        AppError::BadRequest(format!("JSON 解析失败: {err}"))
    }
}

impl From<jsonwebtoken::errors::Error> for AppError {
    fn from(_: jsonwebtoken::errors::Error) -> Self {
        AppError::Unauthorized("登录已过期，请重新登录".into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status();
        if status == StatusCode::INTERNAL_SERVER_ERROR {
            tracing::error!("internal error: {}", self.message());
        }
        let mut resp = (status, Json(json!({ "error": self.message() }))).into_response();
        if let AppError::TooManyRequests(_, retry_after) = self {
            if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
                resp.headers_mut().insert(header::RETRY_AFTER, value);
            }
        }
        resp
    }
}

impl AppError {
    pub fn rate_limited(secs: u64) -> Self {
        AppError::TooManyRequests(
            format!("操作过于频繁，请 {} 后重试", crate::security::login_lockout::human_duration(secs as i64)),
            secs.max(1),
        )
    }

    pub fn lockout_temp(secs: i64) -> Self {
        let secs = secs.max(1);
        AppError::TooManyRequests(
            format!(
                "连续 {} 次密码错误，请 {} 后再试",
                crate::security::login_lockout::SOFT_FAILURES,
                crate::security::login_lockout::human_duration(secs)
            ),
            secs as u64,
        )
    }

    pub fn lockout_hard() -> Self {
        AppError::Locked(
            "连续 7 次密码错误，该登录来源已被永久锁定；请联系管理员使用解锁令牌解锁，或使用已绑定的邮箱验证码登录".into(),
        )
    }
}

pub type Result<T> = std::result::Result<T, AppError>;
