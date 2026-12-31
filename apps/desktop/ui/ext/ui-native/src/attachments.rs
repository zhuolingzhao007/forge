//! Chat attachments: validate base64 payloads from the UI, persist them under
//! the data directory, and build the augmented prompt plus image inputs.

use forge_protocol::desktop::RunAttachment;
use forge_protocol::runtime::PromptImage;
use serde_json::{Value, json};
use std::path::Path;

pub(crate) const MAX_ATTACHMENTS: usize = 5;
const MAX_ATTACHMENT_BYTES: usize = 4 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 8 * 1024 * 1024;
const MAX_INLINE_TEXT: usize = 128 * 1024;

#[derive(Debug, Clone)]
pub(crate) struct IncomingAttachment {
    pub name: String,
    pub kind: String,
    pub mime_type: String,
    pub size: usize,
    pub base64: String,
    pub bytes: Vec<u8>,
}

pub(crate) struct StagedAttachments {
    pub suffix: String,
    pub images: Vec<PromptImage>,
    pub meta: Vec<Value>,
}

fn sanitize_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | '"' | '<' | '>' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "file".into()
    } else {
        trimmed.chars().take(80).collect()
    }
}

fn human_size(n: usize) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

pub(crate) fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    let mut padded = false;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            padded = true;
            continue;
        }
        if padded {
            return Err("invalid base64 padding".into());
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err("invalid base64 character".into()),
        };
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    if bits >= 6 {
        return Err("invalid base64 length".into());
    }
    Ok(out)
}

pub(crate) fn parse_attachments(items: Vec<RunAttachment>) -> Result<Vec<IncomingAttachment>, String> {
    if items.len() > MAX_ATTACHMENTS {
        return Err(format!("最多支持 {MAX_ATTACHMENTS} 个附件"));
    }
    let mut total = 0usize;
    let mut out = Vec::new();
    for item in items {
        let raw_name = item.name.trim();
        if raw_name.is_empty() {
            return Err("附件缺少文件名".into());
        }
        let name = sanitize_name(raw_name);
        let mime = if item.mime_type.is_empty() {
            "application/octet-stream".to_string()
        } else {
            item.mime_type
        };
        let kind = if item.kind == "image"
            && mime.starts_with("image/")
            && !mime.contains("svg")
        {
            "image"
        } else {
            "file"
        }
        .to_string();
        let data = item.data_base64;
        if data.is_empty() {
            return Err(format!("附件 {name} 内容为空"));
        }
        let bytes = decode_base64(&data).map_err(|e| format!("附件 {name} 数据无效: {e}"))?;
        if bytes.len() > MAX_ATTACHMENT_BYTES {
            return Err(format!("附件 {name} 超过 4 MB 限制"));
        }
        total += bytes.len();
        if total > MAX_TOTAL_BYTES {
            return Err("附件总大小超过 8 MB 限制".into());
        }
        out.push(IncomingAttachment {
            name,
            kind,
            mime_type: mime,
            size: bytes.len(),
            base64: data,
            bytes,
        });
    }
    Ok(out)
}

pub(crate) fn stage_attachments(
    data_dir: &Path,
    run_id: &str,
    items: &[IncomingAttachment],
) -> Result<StagedAttachments, String> {
    if items.is_empty() {
        return Ok(StagedAttachments { suffix: String::new(), images: Vec::new(), meta: Vec::new() });
    }
    let dir = data_dir.join("attachments").join(sanitize_name(run_id));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut notes = Vec::new();
    let mut blocks = Vec::new();
    let mut images = Vec::new();
    let mut meta = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let disk_name = format!("{:02}-{}", i + 1, item.name);
        let full_path = dir.join(&disk_name);
        std::fs::write(&full_path, &item.bytes).map_err(|e| e.to_string())?;
        let path_str = full_path.to_string_lossy().to_string();
        let size_label = human_size(item.size);
        if item.kind == "image" {
            images.push(PromptImage { data: item.base64.clone(), mime_type: item.mime_type.clone() });
            notes.push(format!(
                "- 图片：{}（{}，{}）已作为图像输入附加并保存到 {}",
                item.name, item.mime_type, size_label, path_str
            ));
        } else {
            let text = std::str::from_utf8(&item.bytes).ok().filter(|t| !t.contains('\0'));
            if let Some(text) = text {
                let truncated = text.len() > MAX_INLINE_TEXT;
                let mut end = MAX_INLINE_TEXT.min(text.len());
                while end > 0 && !text.is_char_boundary(end) {
                    end -= 1;
                }
                let shown = &text[..end];
                if truncated {
                    notes.push(format!(
                        "- 文件：{}（{}，{}）内容超过 128 KB，已内联前 128 KB 并保存完整文件到 {}",
                        item.name, item.mime_type, size_label, path_str
                    ));
                } else {
                    notes.push(format!(
                        "- 文件：{}（{}，{}）内容已内联在下方，同时保存到 {}",
                        item.name, item.mime_type, size_label, path_str
                    ));
                }
                blocks.push(format!("<file name=\"{}\" path=\"{}\">\n{}\n</file>", item.name, path_str, shown));
            } else {
                notes.push(format!(
                    "- 文件：{}（{}，{}）已保存到 {}（二进制内容未内联，模型无法直接读取）",
                    item.name, item.mime_type, size_label, path_str
                ));
            }
        }
        meta.push(json!({
            "name": item.name,
            "kind": item.kind,
            "mimeType": item.mime_type,
            "size": item.size,
        }));
    }
    let mut suffix = format!("\n\n[用户上传的附件]\n{}", notes.join("\n"));
    if !blocks.is_empty() {
        suffix.push_str("\n\n");
        suffix.push_str(&blocks.join("\n\n"));
    }
    if !images.is_empty() {
        let encoded = serde_json::to_vec(&images).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("images.json"), encoded).map_err(|e| e.to_string())?;
    }
    Ok(StagedAttachments {
        suffix,
        images,
        meta,
    })
}

pub(crate) fn load_prompt_images(
    data_dir: &Path,
    run_id: &str,
) -> Result<Vec<PromptImage>, String> {
    let path = data_dir
        .join("attachments")
        .join(sanitize_name(run_id))
        .join("images.json");
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64_and_rejects_garbage() {
        assert_eq!(decode_base64("YWJj").unwrap(), b"abc");
        assert_eq!(decode_base64("44GT44KT44Gr44Gh44Gv").unwrap(), "こんにちは".as_bytes());
        assert_eq!(decode_base64("").unwrap(), Vec::<u8>::new());
        assert!(decode_base64("not base64!").is_err());
        assert!(decode_base64("a").is_err());
        assert!(decode_base64("AA==AA").is_err());
    }

    #[test]
    fn parses_and_stages_text_and_image_attachments() {
        let dir = std::env::temp_dir().join(format!("forge-attachments-{}", std::process::id()));
        let params = json!([
            {
                "name": "../设计 notes.md",
                "kind": "file",
                "mimeType": "text/markdown",
                "size": 3,
                "dataBase64": "YWJj"
            },
            {
                "name": "shot.png",
                "kind": "image",
                "mimeType": "image/png",
                "size": 3,
                "dataBase64": "AQID"
            }
        ]);
        let items = parse_attachments(serde_json::from_value(params).unwrap()).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name, "设计 notes.md");
        assert_eq!(items[1].kind, "image");

        let staged = stage_attachments(&dir, "run-1", &items).unwrap();
        assert_eq!(staged.images.len(), 1);
        assert_eq!(staged.images[0].mime_type, "image/png");
        assert_eq!(staged.images[0].data, "AQID");
        assert!(staged.suffix.contains(">\nabc\n</file>"));
        assert!(staged.suffix.contains("shot.png"));
        assert_eq!(staged.meta.len(), 2);
        assert!(dir.join("attachments/run-1/01-设计 notes.md").exists());
        assert!(dir.join("attachments/run-1/02-shot.png").exists());
        let restored = load_prompt_images(&dir, "run-1").unwrap();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].data, "AQID");
        assert_eq!(restored[0].mime_type, "image/png");
        assert!(load_prompt_images(&dir, "older-run").unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_too_many_and_truncates_oversized_text() {
        let many: Vec<Value> = (0..6)
            .map(|i| json!({"name": format!("f{i}.txt"), "dataBase64": "YQ=="}))
            .collect();
        assert!(parse_attachments(serde_json::from_value(json!(many)).unwrap()).is_err());
        let big = json!([{"name": "big.txt", "mimeType": "text/plain", "dataBase64": "AAAA"}]);
        let parsed = parse_attachments(serde_json::from_value(big).unwrap()).unwrap();
        assert_eq!(parsed[0].size, 3);
        let mut items = parsed;
        items[0].bytes = vec![b'a'; MAX_INLINE_TEXT + 1];
        items[0].size = items[0].bytes.len();
        let dir = std::env::temp_dir().join(format!("forge-attachments-big-{}", std::process::id()));
        let staged = stage_attachments(&dir, "run-big", &items).unwrap();
        assert!(staged.suffix.contains("已内联前 128 KB"));
        assert!(staged.suffix.contains("<file name=\"big.txt\""));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
