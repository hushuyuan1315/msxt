use crate::{
    auth::AdminAuth,
    db::{get_settings, settings_map},
    error::{AppError, Result},
    state::AppState,
    r2_storage::{load_r2_config, test_connection, R2Config},
};
use axum::{extract::State, Json};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Serialize)]
pub struct StorageConfigView {
    pub storage_type: String,
    pub r2_endpoint: String,
    pub r2_region: String,
    pub r2_bucket: String,
    pub r2_access_key_id: String,
    pub r2_secret_key_set: bool,
    pub r2_public_base_url: String,
}

#[derive(Debug, Deserialize)]
pub struct StorageConfigPayload {
    pub storage_type: String,
    pub r2_endpoint: Option<String>,
    pub r2_region: Option<String>,
    pub r2_bucket: Option<String>,
    pub r2_access_key_id: Option<String>,
    pub r2_secret_access_key: Option<String>,
    pub r2_public_base_url: Option<String>,
}

fn view_from_map(map: &std::collections::HashMap<String, String>) -> StorageConfigView {
    let get = |k: &str| map.get(k).cloned().unwrap_or_default();
    StorageConfigView {
        storage_type: get("storage_type"),
        r2_endpoint: get("r2_endpoint"),
        r2_region: get("r2_region"),
        r2_bucket: get("r2_bucket"),
        r2_access_key_id: get("r2_access_key_id"),
        r2_secret_key_set: !get("r2_secret_access_key").is_empty(),
        r2_public_base_url: get("r2_public_base_url"),
    }
}

fn merged_config(
    map: &std::collections::HashMap<String, String>,
    payload: &StorageConfigPayload,
) -> R2Config {
    let get = |k: &str| map.get(k).cloned().unwrap_or_default();
    let pick = |v: &Option<String>, key: &str| match v {
        Some(s) => s.trim().to_string(),
        None => get(key),
    };
    let secret = match &payload.r2_secret_access_key {
        Some(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => get("r2_secret_access_key"),
    };
    R2Config {
        r2_endpoint: pick(&payload.r2_endpoint, "r2_endpoint"),
        r2_region: {
            let r = pick(&payload.r2_region, "r2_region");
            if r.is_empty() { "auto".into() } else { r }
        },
        r2_bucket: pick(&payload.r2_bucket, "r2_bucket"),
        r2_access_key_id: pick(&payload.r2_access_key_id, "r2_access_key_id"),
        r2_secret_access_key: secret,
        r2_public_base_url: pick(&payload.r2_public_base_url, "r2_public_base_url"),
    }
}

fn validate_storage_type(value: &str) -> Result<()> {
    if value != "local" && value != "r2" {
        return Err(AppError::BadRequest("存储方式仅支持 local 或 r2".into()));
    }
    Ok(())
}

pub async fn get_storage_config(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
) -> Result<Json<StorageConfigView>> {
    state.with_conn(|conn| Ok(Json(view_from_map(&settings_map(conn)?))))
}

pub async fn update_storage_config(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Json(payload): Json<StorageConfigPayload>,
) -> Result<Json<StorageConfigView>> {
    validate_storage_type(&payload.storage_type)?;
    let cfg = state.with_conn(|conn| {
        let map = settings_map(conn)?;
        let cfg = merged_config(&map, &payload);
        if payload.storage_type == "r2" && !cfg.is_complete() {
            return Err(AppError::BadRequest(
                "启用 R2 前请填全 Endpoint、Bucket、Access Key ID 与 Secret Access Key".into(),
            ));
        }
        let pairs = [
            ("storage_type", payload.storage_type.clone()),
            ("r2_endpoint", cfg.r2_endpoint.clone()),
            ("r2_region", cfg.r2_region.clone()),
            ("r2_bucket", cfg.r2_bucket.clone()),
            ("r2_access_key_id", cfg.r2_access_key_id.clone()),
            ("r2_secret_access_key", cfg.r2_secret_access_key.clone()),
            ("r2_public_base_url", cfg.r2_public_base_url.clone()),
        ];
        for (k, v) in pairs {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![k, v],
            )?;
        }
        Ok(cfg)
    })?;

    if payload.storage_type == "r2" {
        // 保存前先验一次，凭证错误当场提示
        let _ = test_connection(&cfg).await?;
    }
    state.with_conn(|conn| Ok(Json(view_from_map(&settings_map(conn)?))))
}

pub async fn test_storage_config(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
    Json(payload): Json<StorageConfigPayload>,
) -> Result<Json<serde_json::Value>> {
    let cfg = state.with_conn(|conn| {
        let map = settings_map(conn)?;
        Ok(merged_config(&map, &payload))
    })?;
    let url = test_connection(&cfg).await?;
    Ok(Json(json!({ "ok": true, "url": url })))
}

pub async fn storage_status(
    AdminAuth(_): AdminAuth,
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>> {
    let (storage_type, cfg) = state.with_conn(|conn| {
        let s = get_settings(conn)?;
        let cfg = load_r2_config(conn)?;
        Ok((s.storage_type, cfg))
    })?;
    Ok(Json(json!({
        "storage_type": storage_type,
        "r2_ready": cfg.is_complete(),
        "r2_public_base_url": cfg.r2_public_base_url,
    })))
}
