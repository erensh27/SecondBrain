//! What kind of file an attachment is, and how to show a little of it.
//!
//! The core copies bytes into its content-addressed store and records the MIME
//! type and any text it could pull out. The window decides what that means for
//! the reader: an image is drawn, text is shown, a PDF shows its extracted text
//! or says it has no text layer.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    Pdf,
    Text,
    Other,
}

impl Kind {
    pub fn label(&self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Pdf => "pdf",
            Kind::Text => "text",
            Kind::Other => "file",
        }
    }
}

pub fn kind_of(filename: &str, mime: &str) -> Kind {
    let ext = Path::new(filename)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if mime.starts_with("image/")
        || matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tiff")
    {
        return Kind::Image;
    }
    if mime == "application/pdf" || ext == "pdf" {
        return Kind::Pdf;
    }
    if mime.starts_with("text/")
        || matches!(
            ext.as_str(),
            "txt" | "md" | "csv" | "json" | "yaml" | "yml" | "log" | "rs" | "toml" | "html" | "css" | "js" | "py"
        )
    {
        return Kind::Text;
    }
    Kind::Other
}

pub fn human_size(bytes: u64) -> String {
    let b = bytes as f64;
    if b < 1024.0 {
        format!("{bytes} B")
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    }
}

pub fn read_text_preview(path: &Path, max_bytes: usize) -> Result<String, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let slice = &data[..data.len().min(max_bytes)];
    Ok(String::from_utf8_lossy(slice).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_follow_the_mime_type_first() {
        assert_eq!(kind_of("note.txt", "image/png"), Kind::Image);
        assert_eq!(kind_of("ticket.pdf", "application/pdf"), Kind::Pdf);
        assert_eq!(kind_of("no-extension", "text/plain"), Kind::Text);
        assert_eq!(kind_of("thing.bin", "application/octet-stream"), Kind::Other);
    }

    #[test]
    fn sizes_read_as_people_expect() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(2048), "2.0 KB");
        assert_eq!(human_size(3 * 1024 * 1024), "3.0 MB");
    }
}
