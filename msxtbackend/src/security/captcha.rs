//! 服务端权威验证码：SVG 图像验证码 + 带轨迹风控的滑块拼图验证码
//! 挑战以「服务器密钥加密的自包含令牌」下发，答案不落 KV / 缓存，
//! 签发与校验 0 次存储写入，适配 Cloudflare Workers KV 每天 1000 次写入限额。

use super::token;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

const IMAGE_TTL_SECS: u64 = 120;
const SLIDE_TTL_SECS: u64 = 180;

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const SLIDE_W: i32 = 300;
const SLIDE_H: i32 = 160;
const PIECE: i32 = 44;
const RADIUS: i32 = 20;

/// 5x7 点阵字模：把字符画成几何图块而不是 SVG <text>，
/// 避免答案以明文文本形式出现在图片数据中被脚本直接读取。
fn glyph(ch: char) -> Option<[u8; 7]> {
    Some(match ch {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0E],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x10, 0x1E, 0x01, 0x01, 0x1E],
        '6' => [0x0E, 0x10, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x01, 0x0E],
        _ => return None,
    })
}

#[derive(Serialize, Deserialize)]
struct ImageSecret {
    a: String,
    e: u64,
    i: String,
}

/// 生成 4 位扭曲 SVG 验证码；答案加密进 token，无需任何服务端存储
pub fn create_image_captcha(secret: &str, ip: &str) -> (String, String) {
    let mut rng = rand::thread_rng();
    let answer: String = (0..4)
        .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
        .collect();

    let bg_idx = rng.gen_range(0..4);
    let bgs = ["#f8fafc", "#fefce8", "#eff6ff", "#f0fdf4"];
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="150" height="50" viewBox="0 0 150 50">
<rect width="150" height="50" rx="8" fill="{}"/>"#,
        bgs[bg_idx],
    );
    let colors = ["#1e3a8a", "#0f766e", "#b91c1c", "#7c3aed", "#c2410c", "#0f172a"];
    for _ in 0..2 {
        let x1 = rng.gen_range(0..150);
        let y1 = rng.gen_range(0..50);
        let x2 = rng.gen_range(0..150);
        let y2 = rng.gen_range(0..50);
        let c = colors[rng.gen_range(0..colors.len())];
        let w = rng.gen_range(0.5..0.9);
        svg.push_str(&format!(
            r#"<path d="M{x1} {y1} Q {} {} {x2} {y2}" fill="none" stroke="{c}" stroke-width="{w:.1}" opacity="0.14"/>"#,
            rng.gen_range(0..150),
            rng.gen_range(0..50),
        ));
    }
    for (i, ch) in answer.chars().enumerate() {
        let Some(bits) = glyph(ch) else { continue };
        let x = 12 + (i as i32) * 34 + rng.gen_range(-1..2);
        let y = 9 + rng.gen_range(-1..2);
        let rot = rng.gen_range(-7..8);
        let skew = rng.gen_range(-5..6);
        let color = colors[rng.gen_range(0..colors.len())];
        svg.push_str(&format!(
            r#"<g transform="translate({x} {y}) rotate({rot} 11 15.4) skewX({skew})" fill="{color}" opacity="0.96">"#
        ));
        // 合并同一行连续的点为整段笔画，行间贴合，避免散点造成的割裂感
        for (row, mask) in bits.iter().enumerate() {
            let mut col = 0;
            while col < 5 {
                if mask & (1 << (4 - col)) != 0 {
                    let start = col;
                    while col < 5 && (mask & (1 << (4 - col))) != 0 {
                        col += 1;
                    }
                    let dx = start as f64 * 4.4;
                    let dy = row as f64 * 4.4;
                    let w = (col - start) as f64 * 4.4;
                    svg.push_str(&format!(
                        r#"<rect x="{dx:.1}" y="{dy:.1}" width="{w:.1}" height="4.4" rx="0.6"/>"#
                    ));
                } else {
                    col += 1;
                }
            }
        }
        svg.push_str("</g>");
    }
    for _ in 0..8 {
        let cx = rng.gen_range(0..150);
        let cy = rng.gen_range(0..50);
        let r = rng.gen_range(0.4..1.0);
        svg.push_str(&format!(
            r##"<circle cx="{cx}" cy="{cy}" r="{r:.1}" fill="#475569" opacity="0.16"/>"##
        ));
    }
    svg.push_str("</svg>");

    let id = token::seal(
        secret,
        &serde_json::to_string(&ImageSecret {
            a: answer,
            e: now_secs() + IMAGE_TTL_SECS,
            i: ip.to_string(),
        })
        .unwrap_or_default(),
    );
    (id, svg)
}

pub fn verify_image_captcha(secret: &str, id: &str, input: &str, ip: &str) -> bool {
    let Some(raw) = token::open(secret, id) else {
        return false;
    };
    let Ok(claim) = serde_json::from_str::<ImageSecret>(&raw) else {
        return false;
    };
    claim.e >= now_secs() && claim.i == ip && claim.a.eq_ignore_ascii_case(input.trim())
}

#[derive(Serialize, Deserialize)]
struct SlideSecret {
    target_offset: i32,
    e: u64,
    i: String,
}

#[derive(Serialize, Deserialize)]
pub struct SlideChallenge {
    pub token: String,
    pub background: String,
    pub piece: String,
    pub width: i32,
    pub height: i32,
    pub piece_size: i32,
    pub piece_y: i32,
}

fn decorations() -> (String, Vec<(i32, i32, i32, String)>) {
    let mut rng = rand::thread_rng();
    let schemes = [
        ("#dbeafe", "#93c5fd", "#1d4ed8"),
        ("#dcfce7", "#86efac", "#15803d"),
        ("#fef3c7", "#fcd34d", "#b45309"),
        ("#ede9fe", "#c4b5fd", "#6d28d9"),
        ("#ffe4e6", "#fda4af", "#be123c"),
    ];
    let (c1, c2, accent) = schemes[rng.gen_range(0..schemes.len())];
    let gid = format!("g{}", rng.gen_range(100000..999999));
    let defs = format!(
        r##"<defs><linearGradient id="{gid}" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="{c1}"/><stop offset="100%" stop-color="{c2}"/></linearGradient></defs><rect width="{SLIDE_W}" height="{SLIDE_H}" fill="url(#{gid})"/>"##
    );
    let mut items = Vec::new();
    for _ in 0..11 {
        items.push((
            rng.gen_range(10..SLIDE_W - 10),
            rng.gen_range(10..SLIDE_H - 10),
            rng.gen_range(6..22),
            accent.to_string(),
        ));
    }
    (defs, items)
}

fn render_decorations(items: &[(i32, i32, i32, String)], dx: i32, dy: i32) -> String {
    items
        .iter()
        .map(|(x, y, r, c)| {
            format!(
                r#"<circle cx="{}" cy="{}" r="{r}" fill="{c}" opacity="0.32"/>"#,
                x + dx,
                y + dy
            )
        })
        .collect()
}

/// 服务端签发滑块拼图挑战：加密 token + 目标位移、背景与拼图块 SVG（0 存储写入）
pub fn create_slide_challenge(secret: &str, ip: &str) -> SlideChallenge {
    let mut rng = rand::thread_rng();
    let target_offset = rng.gen_range(45..236);
    let gap_x = target_offset + PIECE / 2;
    let piece_y = 52;
    let gap_y = piece_y + PIECE / 2;
    let (defs, items) = decorations();
    let deco_bg = render_decorations(&items, 0, 0);

    let background = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{SLIDE_W}" height="{SLIDE_H}" viewBox="0 0 {SLIDE_W} {SLIDE_H}">
{defs}{deco_bg}
<circle cx="{gap_x}" cy="{gap_y}" r="{RADIUS}" fill="#0f172a" fill-opacity="0.55" stroke="#ffffff" stroke-width="2.5" stroke-opacity="0.9"/>
<circle cx="{gap_x}" cy="{gap_y}" r="24" fill="none" stroke="#ffffff" stroke-width="1" stroke-dasharray="4 4" stroke-opacity="0.55"/>
</svg>"##
    );

    let deco_piece = render_decorations(&items, -(gap_x - PIECE / 2), -(gap_y - PIECE / 2));
    let piece = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{PIECE}" height="{PIECE}" viewBox="0 0 {PIECE} {PIECE}">
<defs><clipPath id="pclip"><circle cx="{}" cy="{}" r="{RADIUS}"/></clipPath></defs>
<g clip-path="url(#pclip)">{defs}{deco_piece}</g>
<circle cx="{}" cy="{}" r="{RADIUS}" fill="none" stroke="#ffffff" stroke-width="2.5"/>
</svg>"##,
        PIECE / 2,
        PIECE / 2,
        PIECE / 2,
        PIECE / 2,
    );

    let token = token::seal(
        secret,
        &serde_json::to_string(&SlideSecret {
            target_offset,
            e: now_secs() + SLIDE_TTL_SECS,
            i: ip.to_string(),
        })
        .unwrap_or_default(),
    );
    SlideChallenge {
        token,
        background,
        piece,
        width: SLIDE_W,
        height: SLIDE_H,
        piece_size: PIECE,
        piece_y,
    }
}

/// 服务端校验滑块位移 + 鼠标/触摸轨迹（拦截匀速脚本、瞬移、无轨迹直发请求）
pub fn verify_slide(
    secret: &str,
    token: &str,
    offset: i32,
    trace: &[[i64; 2]],
    ip: &str,
) -> bool {
    let Some(raw) = token::open(secret, token) else {
        return false;
    };
    let Ok(claim) = serde_json::from_str::<SlideSecret>(&raw) else {
        return false;
    };
    if claim.e < now_secs() || claim.i != ip {
        return false;
    }
    if (offset - claim.target_offset).abs() > 6 {
        return false;
    }
    if trace.len() < 5 || trace.len() > 500 {
        return false;
    }
    let duration = trace.last().unwrap()[0] - trace.first().unwrap()[0];
    if !(220..=15_000).contains(&duration) {
        return false;
    }
    if trace.first().unwrap()[1] > 14 {
        return false;
    }
    if (trace.last().unwrap()[1] - offset as i64).abs() > 10 {
        return false;
    }

    let mut backtrack: i64 = 0;
    let mut max_step: i64 = 0;
    let mut speeds = Vec::with_capacity(trace.len() - 1);
    let mut steps = Vec::with_capacity(trace.len() - 1);
    for pair in trace.windows(2) {
        let dt = (pair[1][0] - pair[0][0]).max(1);
        let dx = pair[1][1] - pair[0][1];
        if dx < 0 {
            backtrack += -dx;
        }
        max_step = max_step.max(dx);
        speeds.push(dx as f64 / dt as f64);
        steps.push(dx);
    }
    if backtrack > 24 || max_step > 80 {
        return false;
    }
    let mean = speeds.iter().sum::<f64>() / speeds.len() as f64;
    let variance = speeds.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / speeds.len() as f64;
    let std_dev = variance.sqrt();
    let total_move = (trace.last().unwrap()[1] - trace.first().unwrap()[1]).abs();
    // 极短时间的长距离匀速直线运动视为机器生成；短距离整数像素量化是正常的
    if duration < 800 && total_move > 90 && std_dev < 0.02 {
        return false;
    }
    // 长距离拖动 + 固定步长刷屏（大量完全相同的 dx）视为脚本
    if duration < 900 && total_move > 90 && std_dev < 0.08 {
        let most_common = steps
            .iter()
            .filter(|&&d| d > 0)
            .fold(std::collections::HashMap::<i64, usize>::new(), |mut m, &d| {
                *m.entry(d).or_default() += 1;
                m
            })
            .values()
            .copied()
            .max()
            .unwrap_or(0);
        if most_common as f64 > steps.len() as f64 * 0.65 {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "captcha-secret-for-tests";
    const IP: &str = "1.2.3.4";

    fn claim_of(token: &str) -> (String, i32) {
        let raw = token::open(SECRET, token).unwrap();
        if let Ok(v) = serde_json::from_str::<ImageSecret>(&raw) {
            return (v.a, 0);
        }
        let v: SlideSecret = serde_json::from_str(&raw).unwrap();
        (String::new(), v.target_offset)
    }

    #[test]
    fn image_captcha_is_stateless_encrypted_and_ip_bound() {
        let (id, svg) = create_image_captcha(SECRET, IP);
        assert!(!svg.contains("<text"), "答案不应以文本形式出现在 SVG 中");
        assert!(!id.contains("img:"), "令牌应自包含而非缓存键");
        let (answer, _) = claim_of(&id);
        assert_eq!(answer.len(), 4);
        assert!(!id.contains(&answer), "令牌密文中不能出现明文答案");
        assert!(verify_image_captcha(SECRET, &id, &answer.to_lowercase(), IP));
        assert!(!verify_image_captcha(SECRET, &id, &answer, "9.9.9.9")); // 跨 IP 不可复用
        assert!(!verify_image_captcha("other-secret", &id, &answer, IP)); // 密钥错误拒绝
        assert!(!verify_image_captcha(SECRET, &id, "0000", IP)); // 答案错误拒绝
    }

    #[test]
    fn slide_rejects_wrong_offset_and_bot_trace() {
        let ch = create_slide_challenge(SECRET, IP);
        let target = claim_of(&ch.token).1;
        let human: Vec<[i64; 2]> = (0..=18)
            .map(|i| {
                let t = i * 38 + (i * i) % 7;
                let x = (target as f64 * (i as f64 / 18.0).powf(0.85)).round() as i64;
                [t, x]
            })
            .collect();
        assert!(verify_slide(SECRET, &ch.token, target, &human, IP));
        assert!(!verify_slide(SECRET, &ch.token, target, &human, "9.9.9.9"));

        let ch2 = create_slide_challenge(SECRET, IP);
        let s2 = claim_of(&ch2.token).1;
        assert!(!verify_slide(
            SECRET,
            &ch2.token,
            s2 + 20,
            &[[0, 0], [10, 10], [20, 20], [30, 30], [40, 40]],
            IP
        )); // 位置错 + 匀速机器轨迹

        let ch3 = create_slide_challenge(SECRET, IP);
        let s3 = claim_of(&ch3.token).1;
        assert!(!verify_slide(
            SECRET,
            &ch3.token,
            s3,
            &[[0, 0], [20, s3 as i64], [40, s3 as i64], [60, s3 as i64], [80, s3 as i64]],
            IP
        )); // 瞬移
    }
}
