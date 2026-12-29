//! Thin Tauri IPC command handlers delegating strictly to `secondbrain-core`.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use base64::engine::general_purpose::STANDARD as BASE64_STD;
use base64::Engine;
use chrono::{Duration, Utc};
use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::bookings::{extract_and_save_booking, smart_search, SmartMatchSource};
use secondbrain_core::config::AppSettings;
use secondbrain_core::extract::{ingest_attachment, open_in_os_command};
use secondbrain_core::model::{reclassify_all, ModelClient};
use secondbrain_core::reminders::default_due_soon_window;
use secondbrain_core::search::SearchOptions;
use secondbrain_core::store::{
    Attachment, BookingFields, BookingFieldsPatch, Category, Chunk, ClassificationPreference,
    Item, NewItem, Store, UpdateItem,
};
use secondbrain_core::transfer::{export_backup, import_backup};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, State};

use crate::geometry::{load_window_geometry, save_window_geometry, WindowGeometry};

pub struct AppState {
    pub store: Mutex<Store>,
    pub paths: AppPaths,
    pub settings: Mutex<AppSettings>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppInfoDto {
    pub version: String,
    pub data_dir: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemDto {
    pub id: String,
    pub title: String,
    pub body: String,
    pub source_url: Option<String>,
    pub kind: String,
    pub category_id: Option<String>,
    pub category_confidence: Option<f64>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<Item> for ItemDto {
    fn from(v: Item) -> Self {
        Self {
            id: v.id,
            title: v.title,
            body: v.body,
            source_url: v.source_url,
            kind: v.kind,
            category_id: v.category_id,
            category_confidence: v.category_confidence,
            created_at: v.created_at,
            updated_at: v.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CategoryDto {
    pub id: String,
    pub name: String,
    pub description: String,
    pub examples: Vec<String>,
    pub color: Option<String>,
}

impl From<Category> for CategoryDto {
    fn from(v: Category) -> Self {
        Self {
            id: v.id,
            name: v.name,
            description: v.description,
            examples: v.examples,
            color: v.color,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BookingFieldsDto {
    pub id: String,
    pub item_id: String,
    pub booking_type: Option<String>,
    pub vendor: Option<String>,
    pub reference_code: Option<String>,
    pub origin: Option<String>,
    pub destination: Option<String>,
    pub travel_date: Option<String>,
    pub location: Option<String>,
    pub amount_cents: Option<i64>,
    pub currency: Option<String>,
    pub raw_confidence: Option<f64>,
    pub user_verified: bool,
}

impl From<BookingFields> for BookingFieldsDto {
    fn from(v: BookingFields) -> Self {
        Self {
            id: v.id,
            item_id: v.item_id,
            booking_type: v.booking_type,
            vendor: v.vendor,
            reference_code: v.reference_code,
            origin: v.origin,
            destination: v.destination,
            travel_date: v.travel_date,
            location: v.location,
            amount_cents: v.amount_cents,
            currency: v.currency,
            raw_confidence: v.raw_confidence,
            user_verified: v.user_verified,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AttachmentDto {
    pub id: String,
    pub item_id: String,
    pub original_name: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub extracted_text: Option<String>,
    pub created_at: String,
}

impl From<Attachment> for AttachmentDto {
    fn from(v: Attachment) -> Self {
        Self {
            id: v.id,
            item_id: v.item_id,
            original_name: v.original_name,
            mime_type: v.mime_type,
            size_bytes: v.size_bytes,
            sha256: v.sha256,
            extracted_text: v.extracted_text,
            created_at: v.created_at,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ReminderDto {
    pub id: String,
    pub item_id: String,
    pub due_at: String,
    pub snoozed_until: Option<String>,
    pub fired_at: Option<String>,
    pub dismissed_at: Option<String>,
}

impl From<secondbrain_core::reminders::Reminder> for ReminderDto {
    fn from(v: secondbrain_core::reminders::Reminder) -> Self {
        Self {
            id: v.id,
            item_id: v.item_id,
            due_at: v.due_at,
            snoozed_until: v.snoozed_until,
            fired_at: v.fired_at,
            dismissed_at: v.dismissed_at,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ChunkDto {
    pub id: String,
    pub item_id: String,
    pub attachment_id: Option<String>,
    pub chunk_index: usize,
    pub content: String,
}

impl From<Chunk> for ChunkDto {
    fn from(v: Chunk) -> Self {
        Self {
            id: v.id,
            item_id: v.item_id,
            attachment_id: v.attachment_id,
            chunk_index: v.chunk_index,
            content: v.content,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemDetailDto {
    pub item: ItemDto,
    pub booking_fields: Option<BookingFieldsDto>,
    pub attachments: Vec<AttachmentDto>,
    pub reminders: Vec<ReminderDto>,
    pub chunks: Vec<ChunkDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchHitDto {
    pub item_id: String,
    pub title: String,
    pub category_id: Option<String>,
    pub score: f64,
    pub source: String,
    pub snippet: String,
    pub is_fallback: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AttachmentPreviewDto {
    pub kind: String,
    pub mime_type: String,
    pub text: Option<String>,
    pub data_uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PaletteEntryDto {
    pub kind: String,
    pub id: String,
    pub label: String,
    pub subtitle: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SettingsDto {
    pub base_url: String,
    pub chat_model: Option<String>,
    pub embedding_model: Option<String>,
    pub has_api_key: bool,
    pub timeout_ms: u64,
}

impl From<&AppSettings> for SettingsDto {
    fn from(s: &AppSettings) -> Self {
        Self {
            base_url: s.base_url.clone(),
            chat_model: s.chat_model.clone(),
            embedding_model: s.embedding_model.clone(),
            has_api_key: s.api_key.as_ref().is_some_and(|k| !k.is_empty()),
            timeout_ms: s.timeout_ms,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ConnectionStatusDto {
    pub reachable: bool,
    pub latency_ms: Option<u64>,
    pub models: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReclassifySummaryDto {
    pub updated: usize,
    pub skipped: usize,
    pub failed: usize,
    pub offline: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TransferSummaryDto {
    pub categories: usize,
    pub items: usize,
    pub booking_fields: usize,
    pub attachments: usize,
    pub blobs_copied: usize,
    pub reminders: usize,
    pub chunks: usize,
    pub embeddings: usize,
    pub classification_preferences: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CategoryPreviewDto {
    pub category_id: Option<String>,
    pub category_name: String,
    pub confidence: f64,
    pub source: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateCapturePayload {
    pub text: String,
    pub source_url: Option<String>,
    #[serde(default)]
    pub attachment_paths: Vec<String>,
    #[serde(default)]
    pub due_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateItemPayload {
    pub id: String,
    pub title: String,
    pub body: String,
    pub source_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateBookingPayload {
    pub item_id: String,
    pub booking_type: Option<String>,
    pub origin: Option<String>,
    pub destination: Option<String>,
    pub travel_date: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SaveSettingsPayload {
    pub base_url: String,
    pub chat_model: Option<String>,
    pub embedding_model: Option<String>,
    pub api_key: Option<String>,
    pub timeout_ms: u64,
}

fn err_str(err: impl std::fmt::Display) -> String {
    err.to_string()
}

fn built_in_palette_actions() -> Vec<PaletteEntryDto> {
    vec![
        PaletteEntryDto {
            kind: "action".to_string(),
            id: "new-capture".to_string(),
            label: "New Capture".to_string(),
            subtitle: "action · Ctrl+Shift+Space".to_string(),
        },
        PaletteEntryDto {
            kind: "action".to_string(),
            id: "due-soon".to_string(),
            label: "Due Soon".to_string(),
            subtitle: "action · reminders".to_string(),
        },
        PaletteEntryDto {
            kind: "action".to_string(),
            id: "settings".to_string(),
            label: "Settings".to_string(),
            subtitle: "action · model & backup".to_string(),
        },
        PaletteEntryDto {
            kind: "action".to_string(),
            id: "toggle-theme".to_string(),
            label: "Toggle Theme".to_string(),
            subtitle: "action · dark / light".to_string(),
        },
        PaletteEntryDto {
            kind: "action".to_string(),
            id: "reclassify-all".to_string(),
            label: "Reclassify All".to_string(),
            subtitle: "action · local model".to_string(),
        },
        PaletteEntryDto {
            kind: "action".to_string(),
            id: "export-backup".to_string(),
            label: "Export Backup".to_string(),
            subtitle: "action · data safety".to_string(),
        },
    ]
}

/// Pure helper filtering built-in actions, categories, and items for the command palette.
pub fn filter_palette_entries(
    query: &str,
    categories: &[Category],
    items: &[Item],
) -> Vec<PaletteEntryDto> {
    let q = query.trim().to_ascii_lowercase();
    let mut out = Vec::new();

    for action in built_in_palette_actions() {
        if q.is_empty() || action.label.to_ascii_lowercase().contains(&q) {
            out.push(action);
        }
    }

    for cat in categories {
        if q.is_empty() || cat.name.to_ascii_lowercase().contains(&q) {
            out.push(PaletteEntryDto {
                kind: "category".to_string(),
                id: cat.id.clone(),
                label: cat.name.clone(),
                subtitle: "category".to_string(),
            });
        }
    }

    for item in items.iter().take(50) {
        if q.is_empty()
            || item.title.to_ascii_lowercase().contains(&q)
            || item.body.to_ascii_lowercase().contains(&q)
        {
            out.push(PaletteEntryDto {
                kind: "item".to_string(),
                id: item.id.clone(),
                label: item.title.clone(),
                subtitle: "item".to_string(),
            });
        }
    }

    out
}

const RULE_STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "from", "this", "that", "your", "into", "over", "have", "will",
    "would", "should", "could", "about", "after", "before", "just", "some", "more", "than", "then",
];

fn tokenize_for_rules(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            buf.extend(ch.to_lowercase());
        } else if !buf.is_empty() {
            if buf.len() >= 2 && !RULE_STOPWORDS.contains(&buf.as_str()) {
                out.push(buf.clone());
            }
            buf.clear();
        }
    }
    if buf.len() >= 2 && !RULE_STOPWORDS.contains(&buf.as_str()) {
        out.push(buf);
    }
    out
}

/// Deterministic zero-network scorer over category metadata and user correction preferences.
pub fn predict_category_local(
    text: &str,
    categories: &[Category],
    preferences: &[ClassificationPreference],
) -> CategoryPreviewDto {
    if categories.is_empty() || text.trim().is_empty() {
        return CategoryPreviewDto {
            category_id: None,
            category_name: "Uncategorized".to_string(),
            confidence: 0.0,
            source: "none".to_string(),
        };
    }

    let tokens = tokenize_for_rules(text);
    if tokens.is_empty() {
        return CategoryPreviewDto {
            category_id: None,
            category_name: "Uncategorized".to_string(),
            confidence: 0.0,
            source: "rules".to_string(),
        };
    }

    let mut pref_boost: std::collections::HashMap<&str, f64> = std::collections::HashMap::new();
    for pref in preferences {
        let sig = pref.signal.to_ascii_lowercase();
        if text.to_ascii_lowercase().contains(&sig) {
            *pref_boost.entry(pref.category_id.as_str()).or_insert(0.0) +=
                pref.weight.min(5.0) * 1.25;
        }
    }

    let mut best: Option<(&Category, f64)> = None;
    let mut total = 0.0_f64;

    for cat in categories {
        let mut score = *pref_boost.get(cat.id.as_str()).unwrap_or(&0.0);
        let name_toks = tokenize_for_rules(&cat.name);
        let desc_toks = tokenize_for_rules(&cat.description);
        let example_toks: Vec<String> = cat
            .examples
            .iter()
            .flat_map(|ex| tokenize_for_rules(ex))
            .collect();

        for tok in &tokens {
            if name_toks.contains(tok) {
                score += 4.0;
            }
            if example_toks.contains(tok) {
                score += 2.5;
            }
            if desc_toks.contains(tok) {
                score += 1.0;
            }
        }

        // Domain hints keep common captures snappy even with terse default descriptions.
        let lower_name = cat.name.to_ascii_lowercase();
        let lower_text = text.to_ascii_lowercase();
        if (lower_name.contains("booking") || lower_name.contains("travel"))
            && ["train", "flight", "ticket", "pnr", "hotel", "invoice", "receipt", "bus"]
                .iter()
                .any(|kw| lower_text.contains(kw))
        {
            score += 3.5;
        }
        if lower_name.contains("read")
            && ["http://", "https://", "article", "essay", "blog", "paper"]
                .iter()
                .any(|kw| lower_text.contains(kw))
        {
            score += 3.0;
        }
        if lower_name.contains("task")
            && ["todo", "remind", "deadline", "tomorrow", "submit", "call", "buy"]
                .iter()
                .any(|kw| lower_text.contains(kw))
        {
            score += 2.5;
        }

        if score > 0.0 {
            total += score;
            if best.is_none_or(|(_, s)| score > s) {
                best = Some((cat, score));
            }
        }
    }

    match best {
        Some((cat, top)) if total > 0.0 => {
            let share = top / total;
            let evidence = (top / 8.0).min(1.0);
            let confidence = (share * (0.55 + 0.45 * evidence)).clamp(0.1, 0.95);
            CategoryPreviewDto {
                category_id: Some(cat.id.clone()),
                category_name: cat.name.clone(),
                confidence,
                source: "rules".to_string(),
            }
        }
        _ => {
            let fallback = categories
                .iter()
                .find(|c| c.name.to_ascii_lowercase().contains("note"))
                .or_else(|| categories.first());
            match fallback {
                Some(cat) => CategoryPreviewDto {
                    category_id: Some(cat.id.clone()),
                    category_name: cat.name.clone(),
                    confidence: 0.0,
                    source: "rules".to_string(),
                },
                None => CategoryPreviewDto {
                    category_id: None,
                    category_name: "Uncategorized".to_string(),
                    confidence: 0.0,
                    source: "none".to_string(),
                },
            }
        }
    }
}

fn load_detail_locked(store: &Store, item_id: &str) -> Result<ItemDetailDto, String> {
    let item = store.get_item(item_id).map_err(err_str)?;
    let booking_fields = store
        .get_booking_fields(item_id)
        .map_err(err_str)?
        .map(BookingFieldsDto::from);
    let attachments = store
        .list_attachments_for_item(item_id)
        .map_err(err_str)?
        .into_iter()
        .map(AttachmentDto::from)
        .collect();
    let reminders = store
        .list_reminders_for_item(item_id)
        .map_err(err_str)?
        .into_iter()
        .map(ReminderDto::from)
        .collect();
    let chunks = store
        .list_chunks_for_item(item_id)
        .map_err(err_str)?
        .into_iter()
        .map(ChunkDto::from)
        .collect();

    Ok(ItemDetailDto {
        item: ItemDto::from(item),
        booking_fields,
        attachments,
        reminders,
        chunks,
    })
}

fn find_attachment_by_id(store: &Store, attachment_id: &str) -> Result<Attachment, String> {
    let items = store.list_items(10_000, 0).map_err(err_str)?;
    for item in items {
        let atts = store.list_attachments_for_item(&item.id).map_err(err_str)?;
        if let Some(found) = atts.into_iter().find(|a| a.id == attachment_id) {
            return Ok(found);
        }
    }
    Err(format!("Not found: attachment {attachment_id}"))
}

#[tauri::command]
pub fn get_app_info(state: State<'_, AppState>) -> AppInfoDto {
    AppInfoDto {
        version: secondbrain_core::CRATE_VERSION.to_string(),
        data_dir: state.paths.data_dir().to_string_lossy().into_owned(),
    }
}

#[tauri::command]
pub fn list_items(
    state: State<'_, AppState>,
    limit: usize,
    offset: usize,
) -> Result<Vec<ItemDto>, String> {
    let store = state.store.lock().map_err(err_str)?;
    store
        .list_items(limit, offset)
        .map(|items| items.into_iter().map(ItemDto::from).collect())
        .map_err(err_str)
}

#[tauri::command]
pub fn get_item_detail(
    state: State<'_, AppState>,
    item_id: String,
) -> Result<ItemDetailDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    load_detail_locked(&store, &item_id)
}

#[tauri::command]
pub fn create_item_capture(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    payload: CreateCapturePayload,
) -> Result<ItemDetailDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    let trimmed = payload.text.trim();
    let title: String = trimmed
        .lines()
        .next()
        .unwrap_or("Captured note")
        .chars()
        .take(80)
        .collect();
    let kind = if payload.source_url.is_some() {
        "link"
    } else if !payload.attachment_paths.is_empty() {
        "document"
    } else {
        "note"
    };

    let cats = store.list_categories().unwrap_or_default();
    let prefs = store.list_classification_preferences().unwrap_or_default();
    let guessed = predict_category_local(trimmed, &cats, &prefs);
    let initial_conf = if guessed.confidence > 0.0 {
        Some(guessed.confidence)
    } else {
        None
    };

    let item = store
        .create_item(NewItem {
            title,
            body: trimmed.to_string(),
            source_url: payload.source_url,
            kind: kind.to_string(),
            category_id: guessed.category_id,
            category_confidence: initial_conf,
        })
        .map_err(err_str)?;

    let _ = extract_and_save_booking(&store, &item.id, trimmed);

    for raw_path in &payload.attachment_paths {
        let path = Path::new(raw_path);
        if path.exists() {
            let ingested = ingest_attachment(&store, &item.id, path).map_err(err_str)?;
            if let Some(ext) = ingested.attachment.extracted_text.as_deref() {
                let _ = extract_and_save_booking(&store, &item.id, ext);
            }
        }
    }

    if let Some(due_at) = payload.due_at.as_deref() {
        let trimmed_due = due_at.trim();
        if !trimmed_due.is_empty() {
            store.create_reminder(&item.id, trimmed_due).map_err(err_str)?;
        }
    }

    let detail = load_detail_locked(&store, &item.id)?;
    let _ = app.emit("items-changed", ());
    Ok(detail)
}

#[tauri::command]
pub fn update_item(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    payload: UpdateItemPayload,
) -> Result<ItemDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    let updated = store
        .update_item(
            &payload.id,
            UpdateItem {
                title: Some(payload.title),
                body: Some(payload.body),
                source_url: Some(payload.source_url),
                ..Default::default()
            },
        )
        .map(ItemDto::from)
        .map_err(err_str)?;
    let _ = app.emit("items-changed", ());
    Ok(updated)
}

#[tauri::command]
pub fn delete_item(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    item_id: String,
) -> Result<(), String> {
    let store = state.store.lock().map_err(err_str)?;
    store.delete_item(&item_id).map_err(err_str)?;
    let _ = app.emit("items-changed", ());
    Ok(())
}

#[tauri::command]
pub fn attach_file(
    state: State<'_, AppState>,
    item_id: String,
    source_path: String,
) -> Result<AttachmentDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    let res = ingest_attachment(&store, &item_id, Path::new(&source_path)).map_err(err_str)?;
    if let Some(ext) = res.attachment.extracted_text.as_deref() {
        let _ = extract_and_save_booking(&store, &item_id, ext);
    }
    Ok(AttachmentDto::from(res.attachment))
}

#[tauri::command]
pub fn get_attachment_preview(
    state: State<'_, AppState>,
    attachment_id: String,
) -> Result<AttachmentPreviewDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    let att = find_attachment_by_id(&store, &attachment_id)?;
    let blob_path = store.get_blob_path(&att.sha256).map_err(err_str)?;

    if att.mime_type.starts_with("text/")
        || matches!(
            att.mime_type.as_str(),
            "application/json" | "application/xml" | "application/toml" | "application/x-yaml"
        )
    {
        let raw = fs::read(&blob_path).map_err(err_str)?;
        return Ok(AttachmentPreviewDto {
            kind: "text".to_string(),
            mime_type: att.mime_type,
            text: Some(String::from_utf8_lossy(&raw).into_owned()),
            data_uri: None,
        });
    }

    if att.mime_type.starts_with("image/") {
        let raw = fs::read(&blob_path).map_err(err_str)?;
        let encoded = BASE64_STD.encode(raw);
        return Ok(AttachmentPreviewDto {
            kind: "image".to_string(),
            mime_type: att.mime_type.clone(),
            text: None,
            data_uri: Some(format!("data:{};base64,{encoded}", att.mime_type)),
        });
    }

    if att.mime_type == "application/pdf" {
        let raw = fs::read(&blob_path).map_err(err_str)?;
        let encoded = BASE64_STD.encode(raw);
        return Ok(AttachmentPreviewDto {
            kind: "pdf".to_string(),
            mime_type: att.mime_type,
            text: att.extracted_text,
            data_uri: Some(format!("data:application/pdf;base64,{encoded}")),
        });
    }

    Ok(AttachmentPreviewDto {
        kind: "unsupported".to_string(),
        mime_type: att.mime_type,
        text: None,
        data_uri: None,
    })
}

#[tauri::command]
pub fn open_attachment_in_os(
    state: State<'_, AppState>,
    attachment_id: String,
) -> Result<(), String> {
    let store = state.store.lock().map_err(err_str)?;
    let att = find_attachment_by_id(&store, &attachment_id)?;
    let blob_path = store.get_blob_path(&att.sha256).map_err(err_str)?;
    let mut cmd = open_in_os_command(&blob_path).map_err(err_str)?;
    cmd.spawn().map_err(err_str)?;
    Ok(())
}

#[tauri::command]
pub fn delete_attachment(
    state: State<'_, AppState>,
    attachment_id: String,
    confirm: bool,
) -> Result<AttachmentDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    store
        .delete_attachment_record(&attachment_id, confirm)
        .map(AttachmentDto::from)
        .map_err(err_str)
}

#[tauri::command]
pub fn list_categories(state: State<'_, AppState>) -> Result<Vec<CategoryDto>, String> {
    let store = state.store.lock().map_err(err_str)?;
    store
        .list_categories()
        .map(|cats| cats.into_iter().map(CategoryDto::from).collect())
        .map_err(err_str)
}

#[tauri::command]
pub fn correct_item_category(
    state: State<'_, AppState>,
    item_id: String,
    category_id: String,
) -> Result<ItemDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    store
        .correct_item_category(&item_id, &category_id)
        .map(|(item, _)| ItemDto::from(item))
        .map_err(err_str)
}

#[tauri::command]
pub fn update_booking_fields(
    state: State<'_, AppState>,
    payload: UpdateBookingPayload,
) -> Result<BookingFieldsDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    store
        .update_booking_fields(
            &payload.item_id,
            &BookingFieldsPatch {
                booking_type: payload.booking_type,
                origin: payload.origin,
                destination: payload.destination,
                travel_date: payload.travel_date,
                ..Default::default()
            },
        )
        .map(BookingFieldsDto::from)
        .map_err(err_str)
}

#[tauri::command]
pub fn search_items(
    state: State<'_, AppState>,
    query: String,
    limit: usize,
) -> Result<Vec<SearchHitDto>, String> {
    let store = state.store.lock().map_err(err_str)?;
    let opts = SearchOptions {
        limit,
        ..Default::default()
    };
    let hits = smart_search(&store, &query, None, Utc::now().date_naive(), &opts).map_err(err_str)?;
    Ok(hits
        .into_iter()
        .map(|h| SearchHitDto {
            item_id: h.item_id,
            title: h.title,
            category_id: h.category_id,
            score: h.score,
            source: match h.source {
                SmartMatchSource::StructuredBooking => "booking".to_string(),
                SmartMatchSource::Hybrid => "hybrid".to_string(),
                SmartMatchSource::Fallback => "fallback".to_string(),
            },
            snippet: h.snippet,
            is_fallback: h.is_fallback,
        })
        .collect())
}

#[tauri::command]
pub fn command_palette_search(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<PaletteEntryDto>, String> {
    let store = state.store.lock().map_err(err_str)?;
    let cats = store.list_categories().map_err(err_str)?;
    let items = store.list_items(50, 0).map_err(err_str)?;
    Ok(filter_palette_entries(&query, &cats, &items))
}

#[tauri::command]
pub fn preview_category(
    state: State<'_, AppState>,
    text: String,
) -> Result<CategoryPreviewDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    let cats = store.list_categories().map_err(err_str)?;
    let prefs = store.list_classification_preferences().map_err(err_str)?;
    Ok(predict_category_local(&text, &cats, &prefs))
}

#[tauri::command]
pub fn list_active_reminders(state: State<'_, AppState>) -> Result<Vec<ReminderDto>, String> {
    let store = state.store.lock().map_err(err_str)?;
    store
        .list_due_soon(Utc::now(), Duration::days(3650))
        .map(|list| list.into_iter().map(ReminderDto::from).collect())
        .map_err(err_str)
}

#[tauri::command]
pub fn list_due_soon_reminders(state: State<'_, AppState>) -> Result<Vec<ReminderDto>, String> {
    let store = state.store.lock().map_err(err_str)?;
    store
        .list_due_soon(Utc::now(), default_due_soon_window())
        .map(|list| list.into_iter().map(ReminderDto::from).collect())
        .map_err(err_str)
}

#[tauri::command]
pub fn create_reminder(
    state: State<'_, AppState>,
    item_id: String,
    due_at: String,
) -> Result<ReminderDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    store
        .create_reminder(&item_id, &due_at)
        .map(ReminderDto::from)
        .map_err(err_str)
}

#[tauri::command]
pub fn snooze_reminder(
    state: State<'_, AppState>,
    reminder_id: String,
    minutes: i64,
) -> Result<ReminderDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    store
        .snooze_reminder(&reminder_id, Utc::now(), Duration::minutes(minutes))
        .map(ReminderDto::from)
        .map_err(err_str)
}

#[tauri::command]
pub fn dismiss_reminder(
    state: State<'_, AppState>,
    reminder_id: String,
) -> Result<ReminderDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    store
        .dismiss_reminder(&reminder_id, Utc::now())
        .map(ReminderDto::from)
        .map_err(err_str)
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<SettingsDto, String> {
    let settings = state.settings.lock().map_err(err_str)?;
    Ok(SettingsDto::from(&*settings))
}

#[tauri::command]
pub fn save_settings(
    state: State<'_, AppState>,
    payload: SaveSettingsPayload,
) -> Result<SettingsDto, String> {
    let mut settings = state.settings.lock().map_err(err_str)?;
    let api_key = match payload.api_key {
        Some(k) if !k.trim().is_empty() => Some(k),
        _ => settings.api_key.clone(),
    };
    let updated = AppSettings {
        base_url: payload.base_url,
        chat_model: payload.chat_model,
        embedding_model: payload.embedding_model,
        api_key,
        timeout_ms: payload.timeout_ms,
    };
    updated.save(&state.paths).map_err(err_str)?;
    let dto = SettingsDto::from(&updated);
    *settings = updated;
    Ok(dto)
}

#[tauri::command]
pub fn test_model_connection(state: State<'_, AppState>) -> Result<ConnectionStatusDto, String> {
    let settings = state.settings.lock().map_err(err_str)?.clone();
    let client = ModelClient::new(&settings).map_err(err_str)?;
    let status = client.test_connection();
    Ok(ConnectionStatusDto {
        reachable: status.reachable,
        latency_ms: status.latency_ms,
        models: status.models,
        error: status.error,
    })
}

#[tauri::command]
pub fn reclassify_all_items(state: State<'_, AppState>) -> Result<ReclassifySummaryDto, String> {
    let settings = state.settings.lock().map_err(err_str)?.clone();
    let client = ModelClient::new(&settings).map_err(err_str)?;
    let store = state.store.lock().map_err(err_str)?;
    let summary = reclassify_all(&store, &client).map_err(err_str)?;
    Ok(ReclassifySummaryDto {
        updated: summary.updated,
        skipped: summary.skipped,
        failed: summary.failed,
        offline: summary.offline,
    })
}

#[tauri::command]
pub fn export_backup_cmd(
    state: State<'_, AppState>,
    target_dir: String,
) -> Result<TransferSummaryDto, String> {
    let store = state.store.lock().map_err(err_str)?;
    let summary = export_backup(&store, Path::new(&target_dir)).map_err(err_str)?;
    Ok(TransferSummaryDto {
        categories: summary.categories,
        items: summary.items,
        booking_fields: summary.booking_fields,
        attachments: summary.attachments,
        blobs_copied: summary.blobs_copied,
        reminders: summary.reminders,
        chunks: summary.chunks,
        embeddings: summary.embeddings,
        classification_preferences: summary.classification_preferences,
    })
}

#[tauri::command]
pub fn import_backup_cmd(
    state: State<'_, AppState>,
    source_dir: String,
) -> Result<TransferSummaryDto, String> {
    let mut store = state.store.lock().map_err(err_str)?;
    let summary = import_backup(&mut store, Path::new(&source_dir)).map_err(err_str)?;
    Ok(TransferSummaryDto {
        categories: summary.categories,
        items: summary.items,
        booking_fields: summary.booking_fields,
        attachments: summary.attachments,
        blobs_copied: summary.blobs_copied,
        reminders: summary.reminders,
        chunks: summary.chunks,
        embeddings: summary.embeddings,
        classification_preferences: summary.classification_preferences,
    })
}

#[tauri::command]
pub fn hide_capture_window(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("capture") {
        win.hide().map_err(err_str)?;
    }
    Ok(())
}

#[tauri::command]
pub fn open_main_window(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        win.show().map_err(err_str)?;
        win.set_focus().map_err(err_str)?;
    }
    Ok(())
}

#[tauri::command]
pub fn save_window_geometry_cmd(
    state: State<'_, AppState>,
    geometry: WindowGeometry,
) -> Result<(), String> {
    save_window_geometry(&state.paths, &geometry).map_err(err_str)
}

#[tauri::command]
pub fn load_window_geometry_cmd(state: State<'_, AppState>) -> WindowGeometry {
    load_window_geometry(&state.paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_filters_actions_categories_and_items() {
        let cats = vec![Category {
            id: "c1".to_string(),
            name: "Travel".to_string(),
            description: "Trips".to_string(),
            examples: vec![],
            color: None,
            created_at: "2026-12-28T00:00:00Z".to_string(),
            updated_at: "2026-12-28T00:00:00Z".to_string(),
        }];
        let items = vec![Item {
            id: "i1".to_string(),
            title: "Train ticket Delhi".to_string(),
            body: "confirmed booking".to_string(),
            source_url: None,
            kind: "document".to_string(),
            category_id: Some("c1".to_string()),
            category_confidence: Some(1.0),
            created_at: "2026-12-28T00:00:00Z".to_string(),
            updated_at: "2026-12-28T00:00:00Z".to_string(),
        }];

        let all = filter_palette_entries("", &cats, &items);
        assert!(all.len() >= 8);

        let delhi = filter_palette_entries("delhi", &cats, &items);
        assert_eq!(delhi.len(), 1);
        assert_eq!(delhi[0].kind, "item");
        assert_eq!(delhi[0].id, "i1");

        let travel = filter_palette_entries("travel", &cats, &items);
        assert_eq!(travel.len(), 1);
        assert_eq!(travel[0].kind, "category");
    }

    #[test]
    fn local_category_predictor_matches_keywords_and_preferences() {
        let cats = vec![
            Category {
                id: "c-notes".to_string(),
                name: "Notes".to_string(),
                description: "Everyday notes and ideas.".to_string(),
                examples: vec!["standup notes".to_string()],
                color: None,
                created_at: "2026-12-28T00:00:00Z".to_string(),
                updated_at: "2026-12-28T00:00:00Z".to_string(),
            },
            Category {
                id: "c-bookings".to_string(),
                name: "Bookings & Receipts".to_string(),
                description: "Travel tickets, PNR confirmations, and receipts.".to_string(),
                examples: vec!["train ticket delhi".to_string()],
                color: None,
                created_at: "2026-12-28T00:00:00Z".to_string(),
                updated_at: "2026-12-28T00:00:00Z".to_string(),
            },
        ];

        let ticket = predict_category_local("Train ticket Mumbai to Delhi PNR 1234", &cats, &[]);
        assert_eq!(ticket.category_id.as_deref(), Some("c-bookings"));
        assert!(ticket.confidence > 0.5);
        assert_eq!(ticket.source, "rules");

        let unknown = predict_category_local("qqq zzz", &cats, &[]);
        assert_eq!(unknown.category_id.as_deref(), Some("c-notes"));
        assert_eq!(unknown.confidence, 0.0);

        let prefs = vec![ClassificationPreference {
            id: "p1".to_string(),
            signal: "dentist".to_string(),
            category_id: "c-bookings".to_string(),
            weight: 3.0,
            created_at: "2026-12-28T00:00:00Z".to_string(),
            updated_at: "2026-12-28T00:00:00Z".to_string(),
        }];
        let learned = predict_category_local("Dentist appointment Tuesday", &cats, &prefs);
        assert_eq!(learned.category_id.as_deref(), Some("c-bookings"));
        assert!(learned.confidence > 0.4);
    }
}
