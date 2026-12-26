use crate::{error::{AppError, Result}, models::AuthUser, state::AppState};
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    extract::FromRequestParts,
    http::{header::AUTHORIZATION, request::Parts},
};
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: i64,
    pub username: String,
    pub display_name: String,
    pub exp: usize,
}

pub fn hash_password(password: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::Internal(format!("密码加密失败: {e}")))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn create_token(user: &AuthUser, secret: &str) -> Result<String> {
    let exp = (chrono::Utc::now() + chrono::Duration::days(7)).timestamp() as usize;
    let claims = Claims {
        sub: user.id,
        username: user.username.clone(),
        display_name: user.display_name.clone(),
        exp,
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|e| AppError::Internal(format!("生成令牌失败: {e}")))
}

pub fn decode_token(token: &str, secret: &str) -> Result<Claims> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    let data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )?;
    Ok(data.claims)
}

pub struct AdminAuth(pub Claims);

impl FromRequestParts<AppState> for AdminAuth {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, app_state: &AppState) -> Result<Self> {
        let header = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| AppError::Unauthorized("请先登录".into()))?;
        let token = header
            .strip_prefix("Bearer ")
            .or_else(|| header.strip_prefix("bearer "))
            .ok_or_else(|| AppError::Unauthorized("认证格式错误".into()))?;
        let claims = decode_token(token.trim(), &app_state.jwt_secret)?;

        // 只校验登录态与账号是否仍存在；首次登录的强制改密由后台首页弹窗引导，
        // 不拦截后台接口，确保登录后可正常进入管理后台首页。
        let exists = app_state.with_conn(|conn| crate::db::load_auth_user(conn, claims.sub))?;
        if exists.is_none() {
            return Err(AppError::Unauthorized("账号不存在，请重新登录".into()));
        }
        Ok(AdminAuth(claims))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db::load_auth_user, handlers::auth_security, security::Security};
    use axum::{extract::State, http::Request, Json};
    use std::sync::{Arc, Mutex};

    fn test_state() -> (AppState, String) {
        let path = std::env::temp_dir().join(format!(
            "msxt-setup-test-{}-{}.db",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let conn = crate::db::init_db(path.to_str().unwrap()).unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(conn)),
            jwt_secret: "test-secret".into(),
            security: Security::from_env(),
        };
        (state, path.to_string_lossy().into_owned())
    }

    fn auth_parts(token: &str, path: &str) -> axum::http::request::Parts {
        let req = Request::builder()
            .uri(path)
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .body(())
            .unwrap();
        req.into_parts().0
    }

    #[tokio::test]
    async fn auto_admin_login_then_force_password_change_and_optional_email_bind() {
        let (state, db_path) = test_state();
        let initial = state
            .with_conn(|conn| load_auth_user(conn, 1))
            .unwrap()
            .unwrap();
        assert_eq!(initial.username, "admin");
        assert!(initial.must_change_password);
        assert!(!initial.email_bound);
        assert!(initial.email.is_none());

        // 已有管理员时重复初始化不再创建账号，也不改动其状态
        let again = crate::db::init_db(&db_path).unwrap();
        let count: i64 = again
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .unwrap();
        drop(again);
        assert_eq!(count, 1);
        let still = state
            .with_conn(|conn| load_auth_user(conn, 1))
            .unwrap()
            .unwrap();
        assert_eq!(still.username, initial.username);
        assert_eq!(still.display_name, initial.display_name);
        assert_eq!(still.email, initial.email);
        assert!(still.must_change_password);

        let token = create_token(&initial, &state.jwt_secret).unwrap();

        // 首次登录后直接访问后台接口不被拦截（先进入后台首页，再弹窗改密）
        let mut parts = auth_parts(&token, "/admin/posts");
        assert!(AdminAuth::from_request_parts(&mut parts, &state).await.is_ok());

        // 未绑定邮箱时，邮箱验证码入口不会发码
        let payload = crate::handlers::auth_security::EmailCodeRequest {
            email: "nobody@163.com".into(),
            slide_token: "irrelevant".into(),
            slide_offset: 0,
            slide_trace: vec![],
            turnstile_token: None,
        };
        let err = auth_security::issue_mail_code(
            &state,
            &state.security,
            &payload.email,
            &payload,
            "127.0.0.1",
            true,
        )
        .await
        .err()
        .unwrap();
        assert!(err.to_string().contains("未绑定管理员账号"));

        // 强制改密弹窗：只提供新密码，无需原密码
        let claims = decode_token(&token, &state.jwt_secret).unwrap();
        let pwd_res = crate::handlers::auth_settings::change_password(
            AdminAuth(claims.clone()),
            State(state.clone()),
            Json(crate::handlers::auth_settings::ChangePasswordPayload {
                old_password: None,
                new_password: "strong-new-pass".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(pwd_res.0["user"]["must_change_password"], false);
        assert_eq!(pwd_res.0["user"]["email_bound"], false);

        // 改密完成后，再改密码必须提供正确的原密码
        let bad = crate::handlers::auth_settings::change_password(
            AdminAuth(decode_token(pwd_res.0["token"].as_str().unwrap(), &state.jwt_secret).unwrap()),
            State(state.clone()),
            Json(crate::handlers::auth_settings::ChangePasswordPayload {
                old_password: None,
                new_password: "another-pass".into(),
            }),
        )
        .await
        .err()
        .unwrap();
        assert!(bad.to_string().contains("原密码不正确"));

        // 绑定邮箱为可选操作：注入一次性验证码并完成绑定（真实流程由 SMTP 投递）
        state
            .security
            .code_cache
            .set("mail:owner@163.com", "123456");
        let bind_res = auth_security::bind_email(
            AdminAuth(claims.clone()),
            State(state.clone()),
            Json(auth_security::BindEmailRequest {
                email: "owner@163.com".into(),
                code: "123456".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(bind_res.0["user"]["email_bound"], true);
        assert_eq!(bind_res.0["user"]["email"], "owner@163.com");

        let mut parts = auth_parts(bind_res.0["token"].as_str().unwrap(), "/admin/posts");
        assert!(AdminAuth::from_request_parts(&mut parts, &state)
            .await
            .is_ok());
        let found = state
            .with_conn(|conn| load_auth_user(conn, 1))
            .unwrap()
            .unwrap();
        assert!(found.email_bound);
        assert!(!found.must_change_password);

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(format!("{db_path}-wal"));
        let _ = std::fs::remove_file(format!("{db_path}-shm"));
    }
}

