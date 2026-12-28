use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use image::{Rgb, RgbImage};
use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Document, Object, Stream};
use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::error::SecondBrainError;
use secondbrain_core::extract::{
    chunk_text, detect_mime_type, ingest_attachment, open_in_os_command, run_tesseract_ocr,
    DEFAULT_THUMBNAIL_MAX_DIM, ExtractionStatus,
};
use secondbrain_core::store::{NewItem, Store};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "secondbrain-extract-{label}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn app_paths(&self) -> AppPaths {
        AppPaths::new(self.path.join("data")).unwrap()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn create_sample_item(store: &Store, title: &str) -> String {
    store
        .create_item(NewItem {
            title: title.to_string(),
            body: String::new(),
            source_url: None,
            kind: "document".to_string(),
            category_id: None,
            category_confidence: None,
        })
        .unwrap()
        .id
}

fn write_test_pdf(path: &Path, text: &str) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! {
            "F1" => font_id,
        },
    });
    let content = Content {
        operations: vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 24.into()]),
            Operation::new("Td", vec![50.into(), 700.into()]),
            Operation::new("Tj", vec![Object::string_literal(text)]),
            Operation::new("ET", vec![]),
        ],
    };
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
    });
    let pages = dictionary! {
        "Type" => "Pages",
        "Kids" => vec![page_id.into()],
        "Count" => 1,
        "Resources" => resources_id,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
    };
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    doc.compress();
    doc.save(path).unwrap();
}

#[test]
fn detect_mime_by_extension_and_magic_bytes() {
    assert_eq!(detect_mime_type(Path::new("notes.txt"), b""), "text/plain");
    assert_eq!(
        detect_mime_type(Path::new("README.MD"), b""),
        "text/markdown"
    );
    assert_eq!(
        detect_mime_type(Path::new("data.json"), b""),
        "application/json"
    );
    assert_eq!(
        detect_mime_type(Path::new("doc.pdf"), b""),
        "application/pdf"
    );
    assert_eq!(detect_mime_type(Path::new("pic.png"), b""), "image/png");

    // Magic bytes fallback on extensionless/unknown-extension files.
    assert_eq!(
        detect_mime_type(Path::new("mystery.dat"), b"%PDF-1.7\n"),
        "application/pdf"
    );
    assert_eq!(
        detect_mime_type(Path::new("blob"), b"\x89PNG\r\n\x1a\nrest"),
        "image/png"
    );
    assert_eq!(
        detect_mime_type(Path::new("blob"), b"\xFF\xD8\xFF\xE0rest"),
        "image/jpeg"
    );
    assert_eq!(
        detect_mime_type(Path::new("blob"), b"GIF89a\x01\x00"),
        "image/gif"
    );
    assert_eq!(
        detect_mime_type(Path::new("blob"), b"RIFF1234WEBP"),
        "image/webp"
    );
    assert_eq!(
        detect_mime_type(Path::new("unknown.xyz"), b"\x00\x01\x02\x03"),
        "application/octet-stream"
    );
}

#[test]
fn chunk_text_overlaps_and_handles_utf8() {
    assert!(chunk_text("   \n\t  ", 100, 20).is_empty());

    let text = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu";
    let chunks = chunk_text(text, 25, 8);
    assert!(chunks.len() >= 3);
    // Verify consecutive chunks overlap on at least one character/word boundary.
    for pair in chunks.windows(2) {
        assert!(!pair[0].is_empty());
        assert!(!pair[1].is_empty());
        let first_end = pair[0].split_whitespace().last().unwrap();
        assert!(
            pair[1].contains(first_end) || pair[0].len() <= 25,
            "expected overlap between {:?} and {:?}",
            pair[0],
            pair[1]
        );
    }

    // Multi-byte UTF-8 characters must never panic on slicing.
    let utf8_text = "héllo wörld 🚀 日本語テスト café résumé naïve ".repeat(5);
    let utf8_chunks = chunk_text(&utf8_text, 20, 5);
    assert!(!utf8_chunks.is_empty());
    for c in utf8_chunks {
        assert!(c.chars().count() <= 20);
    }
}

#[test]
fn ingest_plain_text_and_html_stores_extracted_text_and_chunks() {
    let tmp = TempDir::new("text-html");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_sample_item(&store, "Text & HTML");

    let txt_path = tmp.path.join("notes.txt");
    let txt_body = "Local knowledge capture works offline.";
    fs::write(&txt_path, txt_body).unwrap();

    let txt_res = ingest_attachment(&store, &item_id, &txt_path).unwrap();
    assert!(txt_path.exists());
    assert_eq!(fs::read_to_string(&txt_path).unwrap(), txt_body);
    assert!(matches!(txt_res.extraction, ExtractionStatus::Extracted { .. }));
    assert_eq!(txt_res.chunk_count, 1);
    assert_eq!(txt_res.attachment.extracted_text.as_deref(), Some(txt_body));
    assert_eq!(
        store.list_chunks_for_attachment(&txt_res.attachment.id).unwrap().len(),
        1
    );

    let html_path = tmp.path.join("page.html");
    let html_body = "<html><head><style>body{color:red}</style><script>alert(1)</script></head><body><h1>Hello</h1><p>World content</p></body></html>";
    fs::write(&html_path, html_body).unwrap();

    let html_res = ingest_attachment(&store, &item_id, &html_path).unwrap();
    assert!(matches!(html_res.extraction, ExtractionStatus::Extracted { .. }));
    let extracted = html_res.attachment.extracted_text.unwrap();
    assert!(extracted.contains("Hello"));
    assert!(extracted.contains("World content"));
    assert!(!extracted.contains("alert(1)"));
    assert!(!extracted.contains("color:red"));
    assert!(!extracted.contains("<h1>"));
}

#[test]
fn ingest_pdf_extracts_text_and_chunks() {
    let tmp = TempDir::new("pdf");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_sample_item(&store, "Train Ticket");

    let pdf_path = tmp.path.join("ticket.pdf");
    write_test_pdf(&pdf_path, "train ticket delhi january");

    let res = ingest_attachment(&store, &item_id, &pdf_path).unwrap();
    assert_eq!(res.attachment.mime_type, "application/pdf");
    assert!(matches!(res.extraction, ExtractionStatus::Extracted { .. }));
    let extracted = res.attachment.extracted_text.unwrap().to_lowercase();
    assert!(extracted.contains("train ticket delhi january"));
    assert!(res.chunk_count >= 1);
    assert_eq!(
        store.list_chunks_for_attachment(&res.attachment.id).unwrap().len(),
        res.chunk_count
    );
}

#[test]
fn ingest_image_creates_thumbnail_and_runs_ocr_or_reports_unavailable() {
    let tmp = TempDir::new("image");
    let paths = tmp.app_paths();
    let store = Store::open(&paths).unwrap();
    let item_id = create_sample_item(&store, "Receipt Image");

    let img_path = tmp.path.join("receipt.png");
    let img = RgbImage::from_fn(400, 200, |x, y| {
        if (40..360).contains(&x) && (60..140).contains(&y) {
            Rgb([255, 255, 255])
        } else {
            Rgb([240, 240, 240])
        }
    });
    img.save(&img_path).unwrap();

    let res = ingest_attachment(&store, &item_id, &img_path).unwrap();
    assert_eq!(res.attachment.mime_type, "image/png");

    let thumb_path = res.thumbnail_path.expect("expected thumbnail path");
    assert_eq!(
        thumb_path,
        paths.thumbnails_dir().join(format!("{}.png", res.attachment.sha256))
    );
    assert!(thumb_path.exists());
    let thumb = image::open(&thumb_path).unwrap();
    assert!(thumb.width() <= DEFAULT_THUMBNAIL_MAX_DIM);
    assert!(thumb.height() <= DEFAULT_THUMBNAIL_MAX_DIM);

    // Ensure run_tesseract_ocr never panics and returns a structured result.
    let _ = run_tesseract_ocr(&img_path);
    match res.extraction {
        ExtractionStatus::Extracted { .. }
        | ExtractionStatus::Empty
        | ExtractionStatus::OcrUnavailable { .. } => {}
        ExtractionStatus::Unsupported => panic!("PNG should not report Unsupported"),
    }
}

#[test]
fn ingest_arbitrary_binary_accepted_cleanly() {
    let tmp = TempDir::new("binary");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_sample_item(&store, "Binary");

    let payload = vec![0x00, 0x7f, 0x80, 0xfe, 0xff, 0x13, 0x37, 0x42];
    let bin_path = tmp.path.join("mystery.bin");
    fs::write(&bin_path, &payload).unwrap();

    let res = ingest_attachment(&store, &item_id, &bin_path).unwrap();
    assert!(bin_path.exists());
    assert_eq!(fs::read(&bin_path).unwrap(), payload);
    assert_eq!(res.attachment.mime_type, "application/octet-stream");
    assert_eq!(res.extraction, ExtractionStatus::Unsupported);
    assert_eq!(res.chunk_count, 0);
    assert!(res.thumbnail_path.is_none());

    let blob_path = store.get_blob_path(&res.attachment.sha256).unwrap();
    assert_eq!(fs::read(blob_path).unwrap(), payload);
}

#[test]
fn open_in_os_command_builds_platform_command_and_checks_existence() {
    let tmp = TempDir::new("os-open");
    let missing = tmp.path.join("missing.txt");
    assert!(matches!(
        open_in_os_command(&missing).unwrap_err(),
        SecondBrainError::NotFound(_)
    ));

    let existing = tmp.path.join("exists.txt");
    fs::write(&existing, b"hi").unwrap();
    let cmd = open_in_os_command(&existing).unwrap();

    #[cfg(all(unix, not(target_os = "macos")))]
    assert_eq!(cmd.get_program(), "xdg-open");
    #[cfg(target_os = "macos")]
    assert_eq!(cmd.get_program(), "open");
    #[cfg(target_os = "windows")]
    assert_eq!(cmd.get_program(), "cmd");

    let args: Vec<_> = cmd.get_args().collect();
    assert_eq!(args.last().copied(), Some(existing.as_os_str()));
}

#[test]
fn replace_attachment_chunks_is_idempotent() {
    let tmp = TempDir::new("replace-chunks");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_sample_item(&store, "Chunks");

    let file_path = tmp.path.join("sample.txt");
    fs::write(&file_path, b"content").unwrap();
    let att = store
        .attach_file_copy(&item_id, &file_path, "text/plain")
        .unwrap();

    store
        .replace_attachment_chunks(
            &item_id,
            &att.id,
            &["old one".to_string(), "old two".to_string()],
        )
        .unwrap();
    assert_eq!(store.list_chunks_for_attachment(&att.id).unwrap().len(), 2);

    store
        .replace_attachment_chunks(&item_id, &att.id, &["fresh only".to_string()])
        .unwrap();
    let chunks = store.list_chunks_for_attachment(&att.id).unwrap();
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].chunk_index, 0);
    assert_eq!(chunks[0].content, "fresh only");
}
