//! 对局记录文件的压缩与读取（ADR-0234）。
//!
//! 新存档是 `match-*.json.gz`：先紧凑 JSON，再 gzip；读的时候按 gzip 魔数自动判断，
//! 旧的未压缩 `match-*.json` 仍原样可读。JSON 的对象形状 / 字段口径不变。

use std::io::{Read, Write};
use std::path::Path;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::Serialize;

/// 解压 / 读入后的 JSON 上限（与 history 同一口径：正常一局 0.2~0.6 MB）。
pub(crate) const MAX_JSON_BYTES: u64 = 64 * 1024 * 1024;

pub(crate) fn is_gzip(raw: &[u8]) -> bool {
    raw.starts_with(&[0x1f, 0x8b])
}

/// 已是紧凑 JSON 文本的字节 → gzip。
pub(crate) fn gzip_json_bytes(text: &[u8]) -> Result<Vec<u8>, String> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::best());
    enc.write_all(text)
        .map_err(|e| format!("压缩对局记录失败：{e}"))?;
    enc.finish().map_err(|e| format!("压缩对局记录失败：{e}"))
}

/// 只去掉 JSON **字符串外**的空白（空格 / Tab / CR / LF），所有 token 的字节原样保留。
///
/// 旧 `.json` 迁移用它压掉 pretty 缩进，但不 `Value → String` 重序列化 —— 后者会把
/// 原来按 f32 写的 `102.99943542480469` 这类数改写成相邻的 f64 十进制表示。
pub(crate) fn strip_json_whitespace(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut in_string = false;
    let mut escaped = false;
    for &b in raw {
        if in_string {
            out.push(b);
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
        } else {
            match b {
                b'"' => {
                    in_string = true;
                    out.push(b);
                }
                b' ' | b'\n' | b'\r' | b'\t' => {}
                _ => out.push(b),
            }
        }
    }
    out
}

/// 一份完整对局文档 → 紧凑 JSON → gzip 字节（写入器用）。
pub(crate) fn encode_match_document<T: Serialize + ?Sized>(doc: &T) -> Result<Vec<u8>, String> {
    let text = serde_json::to_vec(doc).map_err(|e| format!("序列化对局记录失败：{e}"))?;
    gzip_json_bytes(&text)
}

/// 读到的原始字节（旧明文 / 新 gzip）→ 明文 JSON 字节。
///
/// 解压有上限（`MAX_JSON_BYTES`），防一份被写坏 / 恶意构造的压缩档无限膨胀；
/// 非 gzip 的旧 `.json` 直接返回同样受大小上限约束。
pub(crate) fn decode_json_bytes(raw: &[u8]) -> Result<Vec<u8>, String> {
    if !is_gzip(raw) {
        if raw.len() as u64 > MAX_JSON_BYTES {
            return Err(format!("解压后太大（{} 字节）", raw.len()));
        }
        return Ok(raw.to_vec());
    }
    let mut out = Vec::new();
    GzDecoder::new(raw)
        .take(MAX_JSON_BYTES + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("gzip 解压失败：{e}"))?;
    if out.len() as u64 > MAX_JSON_BYTES {
        return Err("解压后太大".to_string());
    }
    Ok(out)
}

/// 对局记录文件 → JSON 值；兼容旧 `.json` 与新 `.json.gz`。
pub(crate) fn read_match_value(path: &Path) -> Result<serde_json::Value, String> {
    let raw = std::fs::read(path).map_err(|e| format!("读不到：{e}"))?;
    if raw.len() as u64 > MAX_JSON_BYTES {
        return Err(format!("文件太大（{} 字节）", raw.len()));
    }
    let plain = decode_json_bytes(&raw)?;
    serde_json::from_slice(&plain).map_err(|e| format!("JSON 解析失败：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gzip_往返和旧明文兼容() {
        let doc = serde_json::json!({"savedAt": 1, "x": "中文", "arr": [1, 2, 3]});
        let gz = encode_match_document(&doc).unwrap();
        assert_eq!(&gz[..2], &[0x1f, 0x8b]);
        let back: serde_json::Value = serde_json::from_slice(&decode_json_bytes(&gz).unwrap()).unwrap();
        assert_eq!(back, doc);
        let plain = serde_json::to_vec(&doc).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&decode_json_bytes(&plain).unwrap()).unwrap(),
            doc
        );
        assert!(decode_json_bytes(&[0x1f, 0x8b, 0, 1, 2]).is_err(), "坏 gzip 要报错");
    }

    #[test]
    fn 压空白只去字符串外的空白_数字词法原样保留() {
        let raw = b"{\n  \"a\": \"x y \\\" z\",\n  \"num\": 1.2300,\n  \"arr\": [1, 2]\n}";
        assert_eq!(
            strip_json_whitespace(raw),
            br#"{"a":"x y \" z","num":1.2300,"arr":[1,2]}"#.to_vec()
        );
    }
}
