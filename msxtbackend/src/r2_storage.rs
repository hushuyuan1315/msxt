use crate::{db::get_settings, error::{AppError, Result}};
use chrono::Utc;
use hmac::{Hmac, Mac};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct R2Config {
    pub r2_endpoint: String,
    pub r2_region: String,
    pub r2_bucket: String,
    pub r2_access_key_id: String,
    pub r2_secret_access_key: String,
    pub r2_public_base_url: String,
}

impl R2Config {
    pub fn is_complete(&self) -> bool {
        !self.r2_endpoint.trim().is_empty()
            && !self.r2_bucket.trim().is_empty()
            && !self.r2_access_key_id.trim().is_empty()
            && !self.r2_secret_access_key.trim().is_empty()
    }

    pub fn region(&self) -> &str {
        let r = self.r2_region.trim();
        if r.is_empty() { "auto" } else { r }
    }
}

pub fn storage_type(conn: &Connection) -> String {
    get_settings(conn).map(|s| s.storage_type).unwrap_or_else(|_| "local".into())
}

pub fn load_r2_config(conn: &Connection) -> Result<R2Config> {
    let map = crate::db::settings_map(conn)?;
    let get = |k: &str| map.get(k).cloned().unwrap_or_default();
    Ok(R2Config {
        r2_endpoint: get("r2_endpoint"),
        r2_region: get("r2_region"),
        r2_bucket: get("r2_bucket"),
        r2_access_key_id: get("r2_access_key_id"),
        r2_secret_access_key: get("r2_secret_access_key"),
        r2_public_base_url: get("r2_public_base_url"),
    })
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn hmac_bytes(key: &[u8], data: &str) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(data.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

fn encode_key(key: &str) -> String {
    key.split('/')
        .map(|seg| {
            let mut out = String::new();
            for b in seg.bytes() {
                match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                        out.push(b as char)
                    }
                    _ => out.push_str(&format!("%{b:02X}")),
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn request_url(cfg: &R2Config, key: &str) -> Result<url::Url> {
    let endpoint = cfg.r2_endpoint.trim().trim_end_matches('/');
    let bucket = cfg.r2_bucket.trim();
    let base = url::Url::parse(endpoint)
        .map_err(|e| AppError::BadRequest(format!("R2 Endpoint 格式不正确: {e}")))?;
    let path = format!("{}/{}/{}", base.path().trim_end_matches('/'), bucket, encode_key(key));
    base.join(&path)
        .map_err(|e| AppError::BadRequest(format!("R2 URL 构造失败: {e}")))
}

fn signed_headers(
    method: &str,
    url: &url::Url,
    cfg: &R2Config,
    payload_hash: &str,
    content_type: Option<&str>,
) -> Vec<(String, String)> {
    let now = Utc::now();
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = now.format("%Y%m%d").to_string();
    let region = cfg.region();
    let host = match url.port() {
        Some(p) => format!("{}:{}", url.host_str().unwrap_or(""), p),
        None => url.host_str().unwrap_or("").to_string(),
    };

    let mut headers = vec![
        ("host".to_string(), host),
        ("x-amz-content-sha256".to_string(), payload_hash.to_string()),
        ("x-amz-date".to_string(), amz_date.clone()),
    ];
    if let Some(ct) = content_type {
        headers.push(("content-type".to_string(), ct.to_string()));
    }
    headers.sort_by(|a, b| a.0.cmp(&b.0));

    let canonical_headers = headers
        .iter()
        .map(|(k, v)| format!("{k}:{}\n", v.trim()))
        .collect::<String>();
    let signed_hdr_names = headers.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
    let canonical_request = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        method,
        url.path(),
        url.query().unwrap_or(""),
        canonical_headers,
        signed_hdr_names,
        payload_hash
    );
    let scope = format!("{date_stamp}/{region}/s3/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );

    let k_date = hmac_bytes(format!("AWS4{}", cfg.r2_secret_access_key).as_bytes(), &date_stamp);
    let k_region = hmac_bytes(&k_date, region);
    let k_service = hmac_bytes(&k_region, "s3");
    let k_signing = hmac_bytes(&k_service, "aws4_request");
    let signature = hex::encode(hmac_bytes(&k_signing, &string_to_sign));

    headers.push((
        "authorization".to_string(),
        format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={}, Signature={}",
            cfg.r2_access_key_id, signed_hdr_names, signature
        ),
    ));
    headers
}

pub fn public_url(cfg: &R2Config, key: &str, fallback: &url::Url) -> String {
    let base = cfg.r2_public_base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        fallback.to_string()
    } else {
        format!("{}/{}", base, encode_key(key))
    }
}

pub async fn put_object(
    cfg: &R2Config,
    key: &str,
    data: &[u8],
    content_type: &str,
) -> Result<String> {
    if !cfg.is_complete() {
        return Err(AppError::BadRequest("R2 图床配置不完整".into()));
    }
    let url = request_url(cfg, key)?;
    let hash = sha256_hex(data);
    let headers = signed_headers("PUT", &url, cfg, &hash, Some(content_type));

    let client = reqwest::Client::new();
    let mut req = client.put(url.clone()).body(data.to_vec());
    for (name, value) in headers {
        req = req.header(name, value);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("连接 R2 失败: {e}")))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::Internal(format!(
            "R2 上传失败 ({status}): {}",
            body.chars().take(300).collect::<String>()
        )));
    }
    Ok(public_url(cfg, key, &url))
}

pub async fn delete_object(cfg: &R2Config, key: &str) -> Result<()> {
    let url = request_url(cfg, key)?;
    let hash = sha256_hex(b"");
    let headers = signed_headers("DELETE", &url, cfg, &hash, None);
    let client = reqwest::Client::new();
    let mut req = client.delete(url);
    for (name, value) in headers {
        req = req.header(name, value);
    }
    let _ = req.send().await;
    Ok(())
}

/// 列出 R2 中 images/ 前缀下的图片对象（S3 ListObjectsV2）
pub async fn list_objects(cfg: &R2Config, prefix: &str) -> Result<Vec<(String, u64)>> {
    if !cfg.is_complete() {
        return Err(AppError::BadRequest("R2 图床配置不完整".into()));
    }
    let base = format!("{}/{}", cfg.r2_endpoint.trim().trim_end_matches('/'), cfg.r2_bucket.trim());
    let mut endpoint = url::Url::parse(&base)
        .map_err(|e| AppError::BadRequest(format!("R2 Endpoint 格式不正确: {e}")))?;
    // 按 SigV4 规范排序的查询串；prefix 中的 "/" 必须编码为 %2F
    let encoded_prefix = prefix.replace('/', "%2F");
    let query = format!("list-type=2&max-keys=1000&prefix={encoded_prefix}");
    endpoint.set_query(Some(&query));

    let hash = sha256_hex(b"");
    let headers = signed_headers("GET", &endpoint, cfg, &hash, None);
    let client = reqwest::Client::new();
    let mut req = client.get(endpoint);
    for (name, value) in headers {
        req = req.header(name, value);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("连接 R2 失败: {e}")))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(AppError::Internal(format!(
            "R2 列举对象失败 ({status}): {}",
            body.chars().take(300).collect::<String>()
        )));
    }
    let xml = resp.text().await.unwrap_or_default();
    let mut items = Vec::new();
    for block in xml.split("<Contents>").skip(1) {
        let block = block.split("</Contents>").next().unwrap_or("");
        let key = extract_xml_tag(block, "Key");
        let size = extract_xml_tag(block, "Size")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        if let Some(key) = key {
            items.push((key, size));
        }
    }
    Ok(items)
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(xml[start..end].trim().to_string())
}

pub async fn test_connection(cfg: &R2Config) -> Result<String> {
    if !cfg.is_complete() {
        return Err(AppError::BadRequest(
            "请填写 Endpoint、Bucket、Access Key ID 与 Secret Access Key".into(),
        ));
    }
    let key = format!("_msxt_test_{}.txt", Uuid::new_v4().simple());
    let url = put_object(cfg, &key, b"msxt-r2-connection-test", "text/plain").await?;
    let _ = delete_object(cfg, &key).await;
    Ok(url)
}

use uuid::Uuid;
