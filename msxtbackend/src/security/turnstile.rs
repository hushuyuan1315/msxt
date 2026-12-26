//! Cloudflare Turnstile 服务端校验（Free 计划无限次验证，20 widgets / 10 hostnames）
//! 未配置 TURNSTILE_SECRET 时自动跳过，本地仍由图像+滑块验证码与限流兜底。

#[derive(serde::Deserialize)]
struct VerifyResponse {
    success: bool,
}

pub async fn verify(token: &str, secret: &str, remote_ip: Option<&str>) -> Result<bool, String> {
    if secret.is_empty() || token.is_empty() {
        return Ok(false);
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())?;
    let mut form = vec![("secret", secret.to_string()), ("response", token.to_string())];
    if let Some(ip) = remote_ip {
        form.push(("remoteip", ip.to_string()));
    }
    let res = client
        .post("https://challenges.cloudflare.com/turnstile/v0/siteverify")
        .form(&form)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Ok(false);
    }
    let text = res.text().await.map_err(|e| e.to_string())?;
    let body: VerifyResponse = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(body.success)
}
