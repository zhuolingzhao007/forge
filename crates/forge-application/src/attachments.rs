use forge_artifacts::ArtifactStore;
use forge_domain::*;
use forge_store::Storage;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

/// Maximum characters kept in an attachment text representation injected into
/// model context. The full original bytes remain in the artifact store.
pub const TEXT_PREVIEW_CHARS: usize = 24_000;

pub fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut i = 0;
    while i + 3 <= bytes.len() {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8) | bytes[i + 2] as u32;
        out.push(ALPHABET[((n >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((n >> 12) & 63) as usize] as char);
        out.push(ALPHABET[((n >> 6) & 63) as usize] as char);
        out.push(ALPHABET[(n & 63) as usize] as char);
        i += 3;
    }
    let remaining = bytes.len() - i;
    if remaining == 1 {
        let n = (bytes[i] as u32) << 16;
        out.push(ALPHABET[((n >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((n >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if remaining == 2 {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8);
        out.push(ALPHABET[((n >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((n >> 12) & 63) as usize] as char);
        out.push(ALPHABET[((n >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}

pub fn source_extension(ext: &str) -> bool {
    matches!(
        ext,
        "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "go" | "swift" | "kt" | "kts"
            | "java" | "c" | "h" | "cc" | "cpp" | "hpp" | "m" | "mm" | "cs" | "rb" | "php" | "sh"
            | "bash" | "zsh" | "fish" | "lua" | "dart" | "scala" | "gradle" | "sql"
    )
}

pub fn media_type_for_name(name: &str) -> String {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "md" | "markdown" => "text/markdown",
        "txt" | "text" => "text/plain",
        "json" => "application/json",
        "toml" => "application/toml",
        "yaml" | "yml" => "application/yaml",
        "xml" => "application/xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "csv" => "text/csv",
        "log" => "text/x-log",
        "pdf" => "application/pdf",
        "rs" => "text/x-rust",
        "ts" | "tsx" => "text/x-typescript",
        "js" | "jsx" | "mjs" | "cjs" => "text/javascript",
        "py" => "text/x-python",
        "go" => "text/x-go",
        "swift" => "text/x-swift",
        "kt" | "kts" => "text/x-kotlin",
        "java" => "text/x-java",
        "c" | "h" => "text/x-c",
        "cc" | "cpp" | "hpp" => "text/x-c++",
        "sh" | "bash" | "zsh" | "fish" => "text/x-shellscript",
        "sql" => "text/x-sql",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        other if source_extension(other) => "text/plain",
        _ => "application/octet-stream",
    };
    mime.to_string()
}

pub fn artifact_kind_for(media_type: &str, name: &str) -> ArtifactKind {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if media_type.starts_with("image/") {
        ArtifactKind::Image
    } else if ext == "log" {
        ArtifactKind::Log
    } else if source_extension(&ext) {
        ArtifactKind::Source
    } else if media_type.starts_with("text/") || media_type == "application/json" || media_type == "application/pdf" {
        ArtifactKind::Document
    } else {
        ArtifactKind::Other
    }
}

pub fn is_text_media(media_type: &str, name: &str) -> bool {
    if media_type.starts_with("text/") {
        return true;
    }
    if matches!(
        media_type,
        "application/json" | "application/toml" | "application/yaml" | "application/xml" | "application/x-yaml"
    ) {
        return true;
    }
    if media_type == "image/svg+xml" {
        return true;
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    source_extension(&ext) || matches!(ext.as_str(), "json" | "toml" | "yaml" | "yml" | "xml" | "md" | "txt")
}

pub fn image_dimensions(bytes: &[u8], media_type: &str) -> Option<(u32, u32)> {
    if bytes.len() >= 24 && bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return Some((w, h));
    }
    if bytes.len() >= 10 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        let w = u16::from_le_bytes(bytes[6..8].try_into().ok()?) as u32;
        let h = u16::from_le_bytes(bytes[8..10].try_into().ok()?) as u32;
        return Some((w, h));
    }
    if bytes.len() >= 26 && bytes.starts_with(b"BM") {
        let w = i32::from_le_bytes(bytes[18..22].try_into().ok()?) as u32;
        let h = i32::from_le_bytes(bytes[22..26].try_into().ok()?).unsigned_abs();
        return Some((w, h));
    }
    if bytes.len() >= 30 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" && &bytes[12..16] == b"VP8X" {
        let w = 1 + (bytes[24] as u32 | (bytes[25] as u32) << 8 | (bytes[26] as u32) << 16);
        let h = 1 + (bytes[27] as u32 | (bytes[28] as u32) << 8 | (bytes[29] as u32) << 16);
        return Some((w, h));
    }
    if bytes.len() >= 4 && bytes.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        while i + 9 <= bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = bytes[i + 1];
            if marker == 0xFF {
                i += 1;
                continue;
            }
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
                i += 2;
                continue;
            }
            let segment_len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            if matches!(
                marker,
                0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF
            ) {
                let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
                return Some((w, h));
            }
            if segment_len < 2 {
                break;
            }
            i += 2 + segment_len;
        }
        let _ = media_type;
    }
    None
}

fn truncate_chars(text: &str, max_chars: usize) -> (String, bool) {
    if text.chars().count() <= max_chars {
        return (text.to_string(), false);
    }
    (text.chars().take(max_chars).collect(), true)
}

/// Process artifact bytes into model-usable representations. Returns the
/// resulting status, representations and a small metadata object.
pub fn process_attachment(
    bytes: &[u8],
    media_type: &str,
    name: &str,
) -> (AttachmentStatus, Vec<AttachmentRepresentation>, Value) {
    if media_type.starts_with("image/") {
        let dims = image_dimensions(bytes, media_type);
        let mut metadata = json!({ "media_type": media_type });
        if let Some((width, height)) = dims {
            metadata["width"] = json!(width);
            metadata["height"] = json!(height);
        }
        return (
            AttachmentStatus::Ready,
            vec![AttachmentRepresentation {
                kind: "image".into(),
                text: None,
                artifact_id: None,
                metadata,
                truncated: false,
            }],
            json!({ "width": dims.map(|d| d.0), "height": dims.map(|d| d.1) }),
        );
    }
    if is_text_media(media_type, name) {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return (
                AttachmentStatus::Unsupported,
                vec![AttachmentRepresentation {
                    kind: "binary".into(),
                    text: None,
                    artifact_id: None,
                    metadata: json!({ "reason": "text file is not valid UTF-8" }),
                    truncated: false,
                }],
                json!({ "error": "invalid_utf8" }),
            );
        };
        let total_chars = text.chars().count();
        let (preview, truncated) = truncate_chars(text, TEXT_PREVIEW_CHARS);
        let mut representations = vec![AttachmentRepresentation {
            kind: "text".into(),
            text: Some(preview),
            artifact_id: None,
            metadata: json!({ "chars": total_chars, "media_type": media_type }),
            truncated,
        }];
        let mut metadata = json!({ "chars": total_chars, "truncated": truncated });
        let ext = Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if media_type == "application/json" || ext == "json" {
            match serde_json::from_str::<Value>(text) {
                Ok(value) => {
                    let shape = match &value {
                        Value::Null => "null",
                        Value::Bool(_) => "bool",
                        Value::Number(_) => "number",
                        Value::String(_) => "string",
                        Value::Array(_) => "array",
                        Value::Object(_) => "object",
                    };
                    metadata["json_valid"] = json!(true);
                    metadata["json_shape"] = json!(shape);
                    representations.push(AttachmentRepresentation {
                        kind: "json".into(),
                        text: None,
                        artifact_id: None,
                        metadata: json!({ "valid": true, "shape": shape }),
                        truncated: false,
                    });
                }
                Err(err) => {
                    metadata["json_valid"] = json!(false);
                    metadata["json_error"] = json!(err.to_string());
                }
            }
        }
        return (AttachmentStatus::Ready, representations, metadata);
    }
    if media_type == "application/pdf" {
        return (
            AttachmentStatus::Unsupported,
            vec![AttachmentRepresentation {
                kind: "binary".into(),
                text: None,
                artifact_id: None,
                metadata: json!({
                    "reason": "PDF text extraction is not available in this build; original bytes are stored in CAS"
                }),
                truncated: false,
            }],
            json!({ "note": "pdf_text_extraction_unavailable" }),
        );
    }
    (
        AttachmentStatus::Unsupported,
        vec![AttachmentRepresentation {
            kind: "binary".into(),
            text: None,
            artifact_id: None,
            metadata: json!({ "reason": format!("binary media type {media_type} has no text representation") }),
            truncated: false,
        }],
        json!({ "media_type": media_type }),
    )
}

/// One-line/multi-line rendering of an attachment for prompt context.
pub fn describe_attachment(attachment: &Attachment) -> String {
    if attachment.is_image() {
        if let Some((w, h)) = attachment.image_dimensions() {
            return format!(
                "[image {} ({}x{}, {})]",
                attachment.display_name, w, h, attachment.media_type
            );
        }
        return format!("[image {} ({})]", attachment.display_name, attachment.media_type);
    }
    if let Some(text) = attachment.text_preview() {
        let mut out = format!("[{}]\n{}", attachment.display_name, text);
        if attachment.representations.iter().any(|r| r.truncated) {
            out.push_str("\n[truncated]");
        }
        return out;
    }
    format!(
        "[attachment {} ({}, {}, status={})]",
        attachment.display_name,
        attachment.media_type,
        attachment.size_bytes,
        attachment.status.as_str()
    )
}

#[derive(Clone)]
pub struct AttachmentService {
    storage: Arc<Storage>,
    store: Arc<ArtifactStore>,
}

impl AttachmentService {
    pub fn new(storage: Arc<Storage>, data_dir: impl AsRef<Path>) -> Self {
        let store = Arc::new(ArtifactStore::new(data_dir, storage.clone()));
        Self { storage, store }
    }

    pub fn with_store(storage: Arc<Storage>, store: Arc<ArtifactStore>) -> Self {
        Self { storage, store }
    }

    pub fn artifact_store(&self) -> &Arc<ArtifactStore> {
        &self.store
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }

    pub fn import_file(
        &self,
        path: impl AsRef<Path>,
        display_name: Option<&str>,
    ) -> Result<Attachment, ForgeError> {
        let path = path.as_ref();
        let name = display_name
            .map(|s| s.to_string())
            .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .ok_or_else(|| ForgeError::InvalidInput("attachment has no file name".into()))?;
        let media_type = media_type_for_name(&name);
        let kind = artifact_kind_for(&media_type, &name);
        let artifact = self
            .store
            .put_file(path, kind, &media_type, json!({ "display_name": name }))?;
        self.finish_import(artifact, name, media_type)
    }

    pub fn import_bytes(
        &self,
        display_name: &str,
        bytes: &[u8],
        media_type: Option<&str>,
    ) -> Result<Attachment, ForgeError> {
        let media_type = media_type
            .map(|s| s.to_string())
            .unwrap_or_else(|| media_type_for_name(display_name));
        let kind = artifact_kind_for(&media_type, display_name);
        let artifact = self.store.put_bytes(
            bytes,
            kind,
            &media_type,
            json!({ "display_name": display_name }),
        )?;
        self.finish_import(artifact, display_name.to_string(), media_type)
    }

    fn finish_import(
        &self,
        artifact: Artifact,
        display_name: String,
        media_type: String,
    ) -> Result<Attachment, ForgeError> {
        let bytes = self.store.read(&artifact.id)?;
        let (status, representations, metadata) = process_attachment(&bytes, &media_type, &display_name);
        let attachment = Attachment {
            id: AttachmentId::new(),
            artifact_id: artifact.id.clone(),
            display_name,
            media_type,
            size_bytes: artifact.size_bytes,
            status,
            representations,
            metadata,
            created_at: now_millis(),
        };
        self.storage.insert_attachment(&attachment)?;
        self.store.retain(&artifact.id, "attachment", attachment.id.as_str())?;
        Ok(attachment)
    }

    pub fn read_bytes(&self, attachment: &Attachment) -> Result<Vec<u8>, ForgeError> {
        self.store.read(&attachment.artifact_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_store::Storage;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-attachments-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn base64_encode_matches_reference_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"abc"), "YWJj");
        assert_eq!(base64_encode("こんにちは".as_bytes()), "44GT44KT44Gr44Gh44Gv");
    }

    #[test]
    fn parses_png_dimensions_from_header() {
        let mut png = vec![0u8; 33];
        png[..8].copy_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        png[12..16].copy_from_slice(b"IHDR");
        png[16..20].copy_from_slice(&800u32.to_be_bytes());
        png[20..24].copy_from_slice(&600u32.to_be_bytes());
        assert_eq!(image_dimensions(&png, "image/png"), Some((800, 600)));
    }

    #[test]
    fn imports_text_and_image_files_with_representations() {
        let dir = temp_dir("import");
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let service = AttachmentService::new(storage.clone(), &dir);

        let text_path = dir.join("notes.md");
        std::fs::write(&text_path, "# Title\nbody text").unwrap();
        let text = service.import_file(&text_path, None).unwrap();
        assert_eq!(text.status, AttachmentStatus::Ready);
        assert!(text.text_preview().unwrap().contains("body text"));
        assert_eq!(text.display_name, "notes.md");

        let png_path = dir.join("screen.png");
        let mut png = vec![0u8; 33];
        png[..8].copy_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        png[12..16].copy_from_slice(b"IHDR");
        png[16..20].copy_from_slice(&402u32.to_be_bytes());
        png[20..24].copy_from_slice(&874u32.to_be_bytes());
        std::fs::write(&png_path, &png).unwrap();
        let image = service.import_file(&png_path, None).unwrap();
        assert_eq!(image.status, AttachmentStatus::Ready);
        assert_eq!(image.image_dimensions(), Some((402, 874)));
        assert!(describe_attachment(&image).contains("402x874"));
        assert_eq!(service.read_bytes(&image).unwrap(), png);

        // same content imported again shares the content-addressed artifact
        let png_copy = dir.join("screen-copy.png");
        std::fs::write(&png_copy, &png).unwrap();
        let image2 = service.import_file(&png_copy, None).unwrap();
        assert_ne!(image.id, image2.id);
        assert_eq!(image.artifact_id, image2.artifact_id);

        // reopen from disk: attachment metadata and bytes persist
        drop(service);
        let reopened = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let service2 = AttachmentService::new(reopened, &dir);
        let loaded = service2.storage().get_attachment(image.id.as_str()).unwrap().unwrap();
        assert_eq!(service2.read_bytes(&loaded).unwrap(), png);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unsupported_binary_keeps_original_in_cas() {
        let dir = temp_dir("binary");
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let service = AttachmentService::new(storage, &dir);
        let attachment = service
            .import_bytes("archive.bin", &[0, 1, 2, 3], Some("application/octet-stream"))
            .unwrap();
        assert_eq!(attachment.status, AttachmentStatus::Unsupported);
        assert_eq!(service.read_bytes(&attachment).unwrap(), vec![0, 1, 2, 3]);
        assert!(describe_attachment(&attachment).contains("archive.bin"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
