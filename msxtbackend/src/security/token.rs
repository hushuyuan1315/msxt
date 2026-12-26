//! 自包含加密令牌：HMAC-SHA256  keystream + 认证标签，不依赖任何服务端存储。
//! 用于图像验证码与滑块挑战，避免 Cloudflare Workers KV 每天仅 1000 次写入的瓶颈。

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

fn derive_key(secret: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"msxt-seal-key-v1:");
    h.update(secret.as_bytes());
    h.finalize().into()
}

fn keystream(key: &[u8; 32], nonce: &[u8; 12], counter: u32) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts 32-byte keys");
    mac.update(nonce);
    mac.update(&counter.to_be_bytes());
    mac.finalize().into_bytes().into()
}

fn tag(key: &[u8; 32], nonce: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts 32-byte keys");
    mac.update(b"msxt-tag-v1:");
    mac.update(nonce);
    mac.update(ciphertext);
    let full: [u8; 32] = mac.finalize().into_bytes().into();
    let mut out = [0u8; 16];
    out.copy_from_slice(&full[..16]);
    out
}

/// 加密并认证明文，输出 base64url(nonce || ciphertext || tag)
pub fn seal(secret: &str, plaintext: &str) -> String {
    let key = derive_key(secret);
    let mut nonce = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce);
    let mut ciphertext = Vec::with_capacity(plaintext.len());
    for (counter, chunk) in plaintext.as_bytes().chunks(32).enumerate() {
        let ks = keystream(&key, &nonce, counter as u32);
        for (i, b) in chunk.iter().enumerate() {
            ciphertext.push(b ^ ks[i]);
        }
    }
    let t = tag(&key, &nonce, &ciphertext);
    let mut out = Vec::with_capacity(12 + ciphertext.len() + 16);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    out.extend_from_slice(&t);
    URL_SAFE_NO_PAD.encode(out)
}

/// 验证标签并解密；任何篡改、截断或错误密钥都返回 None
pub fn open(secret: &str, token: &str) -> Option<String> {
    if token.is_empty() || token.len() > 1024 {
        return None;
    }
    let raw = URL_SAFE_NO_PAD.decode(token).ok()?;
    if raw.len() < 28 {
        return None;
    }
    let (nonce, rest) = raw.split_at(12);
    let (ciphertext, t) = rest.split_at(rest.len() - 16);
    let key = derive_key(secret);
    let expected = tag(&key, nonce, ciphertext);
    let mut diff = 0u8;
    for (a, b) in t.iter().zip(expected.iter()) {
        diff |= a ^ b;
    }
    if diff != 0 {
        return None;
    }
    let nonce_arr: [u8; 12] = nonce.try_into().ok()?;
    let mut plain = Vec::with_capacity(ciphertext.len());
    for (counter, chunk) in ciphertext.chunks(32).enumerate() {
        let ks = keystream(&key, &nonce_arr, counter as u32);
        for (i, b) in chunk.iter().enumerate() {
            plain.push(b ^ ks[i]);
        }
    }
    String::from_utf8(plain).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_open_roundtrip_and_tamper_detection() {
        let secret = "long-random-server-secret";
        let plain = r#"{"a":"7392","e":1800000000,"i":"1.2.3.4"}"#;
        let token = seal(secret, plain);
        assert!(!token.contains("7392"), "密文中不能出现明文答案");
        assert_eq!(open(secret, &token).as_deref(), Some(plain));
        assert_eq!(open("other-secret", &token), None);

        let mut mutated = token.clone();
        let last = mutated.pop().unwrap();
        mutated.push(if last == 'A' { 'B' } else { 'A' });
        assert_eq!(open(secret, &mutated), None);
    }
}
