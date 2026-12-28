//! Attachment ingestion, MIME detection, text extraction, OCR, chunking, and thumbnails.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use image::imageops::FilterType;
use image::ImageFormat;

use crate::error::{Result, SecondBrainError};
use crate::store::attachments::validate_sha256;
use crate::store::{Attachment, Store};

/// Default maximum character length per text chunk.
pub const DEFAULT_CHUNK_MAX_CHARS: usize = 800;

/// Default character overlap between consecutive text chunks.
pub const DEFAULT_CHUNK_OVERLAP_CHARS: usize = 120;

/// Default maximum width/height (in pixels) for generated PNG thumbnails.
pub const DEFAULT_THUMBNAIL_MAX_DIM: u32 = 256;

/// Outcome of attempting to extract searchable text from an ingested attachment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractionStatus {
    Extracted { chars: usize },
    Empty,
    OcrUnavailable { reason: String },
    Unsupported,
}

/// Summary returned by [`ingest_attachment`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestResult {
    pub attachment: Attachment,
    pub extraction: ExtractionStatus,
    pub chunk_count: usize,
    pub thumbnail_path: Option<PathBuf>,
}

/// Detects MIME type from lowercase file extension first, then falls back to magic bytes.
///
/// Defaults to `"application/octet-stream"` for unknown formats.
pub fn detect_mime_type(path: &Path, header: &[u8]) -> &'static str {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        match ext.to_ascii_lowercase().as_str() {
            "txt" | "log" => return "text/plain",
            "md" | "markdown" => return "text/markdown",
            "json" => return "application/json",
            "csv" => return "text/csv",
            "html" | "htm" => return "text/html",
            "rs" => return "text/x-rust",
            "ts" => return "text/typescript",
            "js" => return "text/javascript",
            "py" => return "text/x-python",
            "yaml" | "yml" => return "application/x-yaml",
            "toml" => return "application/toml",
            "xml" => return "application/xml",
            "pdf" => return "application/pdf",
            "png" => return "image/png",
            "jpg" | "jpeg" => return "image/jpeg",
            "gif" => return "image/gif",
            "webp" => return "image/webp",
            "bmp" => return "image/bmp",
            "tif" | "tiff" => return "image/tiff",
            _ => {}
        }
    }

    if header.starts_with(b"%PDF-") {
        return "application/pdf";
    }
    if header.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "image/png";
    }
    if header.starts_with(b"\xFF\xD8\xFF") {
        return "image/jpeg";
    }
    if header.starts_with(b"GIF87a") || header.starts_with(b"GIF89a") {
        return "image/gif";
    }
    if header.len() >= 12 && header.starts_with(b"RIFF") && &header[8..12] == b"WEBP" {
        return "image/webp";
    }

    "application/octet-stream"
}

/// Strips `<script>...</script>`, `<style>...</style>`, and HTML tags, collapsing whitespace.
pub fn strip_html_tags(input: &str) -> String {
    let without_scripts = strip_tag_block(input, "script");
    let without_styles = strip_tag_block(&without_scripts, "style");

    let mut plain = String::with_capacity(without_styles.len());
    let mut in_tag = false;
    for ch in without_styles.chars() {
        match ch {
            '<' => {
                in_tag = true;
                plain.push(' ');
            }
            '>' => {
                in_tag = false;
                plain.push(' ');
            }
            _ if !in_tag => plain.push(ch),
            _ => {}
        }
    }

    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_tag_block(input: &str, tag_name: &str) -> String {
    let open_pattern = format!("<{tag_name}");
    let close_pattern = format!("</{tag_name}");
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;

    while cursor < input.len() {
        let Some(rel_start) = lower[cursor..].find(&open_pattern) else {
            out.push_str(&input[cursor..]);
            break;
        };
        let start = cursor + rel_start;
        out.push_str(&input[cursor..start]);

        // Ensure tag boundary (next char is whitespace, '>' or '/').
        let after_name = start + open_pattern.len();
        let is_boundary = input[after_name..]
            .chars()
            .next()
            .is_some_and(|c| c.is_whitespace() || c == '>' || c == '/');
        if !is_boundary {
            out.push_str(&input[start..after_name]);
            cursor = after_name;
            continue;
        }

        if let Some(rel_close) = lower[after_name..].find(&close_pattern) {
            let close_start = after_name + rel_close;
            if let Some(rel_gt) = lower[close_start..].find('>') {
                cursor = close_start + rel_gt + 1;
                out.push(' ');
                continue;
            }
        }
        // Unclosed block: drop remainder.
        break;
    }

    out
}

/// Deterministically splits `text` into overlapping UTF-8-safe chunks.
///
/// Prefers whitespace breaks in the final quarter of each window. Skips whitespace-only chunks.
pub fn chunk_text(text: &str, max_chars: usize, overlap_chars: usize) -> Vec<String> {
    if max_chars == 0 || text.trim().is_empty() {
        return Vec::new();
    }

    let overlap = if overlap_chars >= max_chars {
        max_chars / 4
    } else {
        overlap_chars
    };

    let chars: Vec<char> = text.chars().collect();
    let total = chars.len();
    let mut chunks = Vec::new();
    let mut start = 0usize;

    while start < total {
        let hard_end = (start + max_chars).min(total);
        let mut end = hard_end;

        if hard_end < total {
            let quarter_start = start + (max_chars * 3) / 4;
            if let Some(ws_pos) = chars[quarter_start..hard_end]
                .iter()
                .rposition(|c| c.is_whitespace())
            {
                let candidate = quarter_start + ws_pos;
                if candidate > start {
                    end = candidate;
                }
            }
        }

        let chunk: String = chars[start..end].iter().collect();
        let trimmed = chunk.trim();
        if !trimmed.is_empty() {
            chunks.push(trimmed.to_string());
        }

        if end >= total {
            break;
        }

        let next_start = end.saturating_sub(overlap);
        start = if next_start <= start {
            end
        } else {
            next_start
        };
    }

    chunks
}

/// Extracts text from all pages of a PDF in ascending page number order via `lopdf`.
pub fn extract_pdf_text(path: &Path) -> Result<String> {
    let doc = lopdf::Document::load(path).map_err(|err| {
        SecondBrainError::InvalidPath(format!("failed to load PDF '{}': {err}", path.display()))
    })?;
    let mut page_numbers: Vec<u32> = doc.get_pages().keys().copied().collect();
    page_numbers.sort_unstable();
    if page_numbers.is_empty() {
        return Ok(String::new());
    }
    let text = doc.extract_text(&page_numbers).map_err(|err| {
        SecondBrainError::InvalidPath(format!(
            "failed to extract text from PDF '{}': {err}",
            path.display()
        ))
    })?;
    Ok(text)
}

/// Runs the local `tesseract` CLI directly (without shell interpolation).
pub fn run_tesseract_ocr(path: &Path) -> std::result::Result<String, ExtractionStatus> {
    let output = Command::new("tesseract")
        .arg(path)
        .arg("stdout")
        .output();

    match output {
        Ok(out) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(ExtractionStatus::OcrUnavailable {
                reason: if stderr.is_empty() {
                    format!("tesseract exited with status {}", out.status)
                } else {
                    format!("tesseract failed: {stderr}")
                },
            })
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Err(ExtractionStatus::OcrUnavailable {
            reason: "tesseract executable not found on PATH".to_string(),
        }),
        Err(err) => Err(ExtractionStatus::OcrUnavailable {
            reason: format!("failed to run tesseract: {err}"),
        }),
    }
}

/// Generates an aspect-preserving PNG thumbnail capped at `max_dim` pixels.
///
/// Returns `Ok(None)` non-fatally if the source cannot be decoded as an image.
pub fn generate_thumbnail(
    source_path: &Path,
    thumbnails_dir: &Path,
    sha256: &str,
    max_dim: u32,
) -> Result<Option<PathBuf>> {
    validate_sha256(sha256)?;
    fs::create_dir_all(thumbnails_dir)?;
    let out_path = thumbnails_dir.join(format!("{sha256}.png"));
    if out_path.exists() {
        return Ok(Some(out_path));
    }

    let img = match image::ImageReader::open(source_path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(image::ImageError::IoError)
        .and_then(|reader| reader.decode())
    {
        Ok(img) => img,
        Err(_) => return Ok(None),
    };

    let thumb = if img.width() > max_dim || img.height() > max_dim {
        img.resize(max_dim, max_dim, FilterType::Triangle)
    } else {
        img
    };

    thumb
        .save_with_format(&out_path, ImageFormat::Png)
        .map_err(|err| SecondBrainError::Io(io::Error::other(err)))?;
    Ok(Some(out_path))
}

/// Accepts and copies any file into the content-addressed store, runs best-effort
/// text extraction/OCR, persists chunks, and generates a thumbnail for images.
pub fn ingest_attachment(
    store: &Store,
    item_id: &str,
    source_path: &Path,
) -> Result<IngestResult> {
    let header = read_header_bytes(source_path, 64)?;
    let mime_type = detect_mime_type(source_path, &header);

    let attachment = store.attach_file_copy(item_id, source_path, mime_type)?;
    let blob_path = store.get_blob_path(&attachment.sha256)?;

    let mut thumbnail_path = None;
    let extracted_outcome: std::result::Result<String, ExtractionStatus> = match mime_type {
        "text/html" => {
            let raw = fs::read(&blob_path)?;
            Ok(strip_html_tags(&String::from_utf8_lossy(&raw)))
        }
        m if m.starts_with("text/")
            || matches!(
                m,
                "application/json"
                    | "application/xml"
                    | "application/toml"
                    | "application/x-yaml"
            ) =>
        {
            let raw = fs::read(&blob_path)?;
            Ok(String::from_utf8_lossy(&raw).into_owned())
        }
        "application/pdf" => match extract_pdf_text(&blob_path) {
            Ok(text) => Ok(text),
            Err(_) => Err(ExtractionStatus::Empty),
        },
        "image/png" | "image/jpeg" | "image/tiff" | "image/bmp" | "image/webp" => {
            thumbnail_path = generate_thumbnail(
                &blob_path,
                &store.paths().thumbnails_dir(),
                &attachment.sha256,
                DEFAULT_THUMBNAIL_MAX_DIM,
            )?;
            run_tesseract_ocr(&blob_path)
        }
        "image/gif" => {
            thumbnail_path = generate_thumbnail(
                &blob_path,
                &store.paths().thumbnails_dir(),
                &attachment.sha256,
                DEFAULT_THUMBNAIL_MAX_DIM,
            )?;
            Err(ExtractionStatus::Unsupported)
        }
        _ => Err(ExtractionStatus::Unsupported),
    };

    let (extraction, chunk_count, updated_attachment) = match extracted_outcome {
        Ok(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                (ExtractionStatus::Empty, 0, attachment)
            } else {
                let chars = trimmed.chars().count();
                store.set_attachment_extracted_text(&attachment.id, Some(trimmed))?;
                let chunks = chunk_text(
                    trimmed,
                    DEFAULT_CHUNK_MAX_CHARS,
                    DEFAULT_CHUNK_OVERLAP_CHARS,
                );
                let chunk_count = chunks.len();
                store.replace_attachment_chunks(item_id, &attachment.id, &chunks)?;
                let mut updated = attachment;
                updated.extracted_text = Some(trimmed.to_string());
                (ExtractionStatus::Extracted { chars }, chunk_count, updated)
            }
        }
        Err(status) => (status, 0, attachment),
    };

    Ok(IngestResult {
        attachment: updated_attachment,
        extraction,
        chunk_count,
        thumbnail_path,
    })
}

/// Builds a platform-native [`Command`] to open `path` without shell interpolation.
///
/// Returns [`SecondBrainError::NotFound`] if `path` does not exist.
pub fn open_in_os_command(path: &Path) -> Result<Command> {
    if !path.exists() {
        return Err(SecondBrainError::NotFound(format!(
            "path does not exist: {}",
            path.display()
        )));
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut cmd = Command::new("xdg-open");
        cmd.arg(path);
        Ok(cmd)
    }

    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        cmd.arg(path);
        Ok(cmd)
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", ""]);
        cmd.arg(path);
        Ok(cmd)
    }
}

fn read_header_bytes(path: &Path, max_bytes: usize) -> Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; max_bytes];
    let n = file.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}
