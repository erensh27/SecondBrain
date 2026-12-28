//! The window's view of the library.
//!
//! `secondbrain-core` owns the database, the full-text index, the classifier
//! client and the reminder rows. It stores a category *id*, keeps reminders in
//! their own table, and returns attachments separately, because those are the
//! honest shapes for storage. The window needs the joined shape: a category
//! *name* to draw, the due time that belongs to the item, and the files that go
//! with it.
//!
//! This module is that join, and nothing else. Every write still goes through
//! the core's own API; no SQL is written here and the core is not modified.
//!
//! One inference worth naming: the core records how sure it was
//! (`category_confidence`) but not what decided it, so the "filed by" line is
//! derived from the stored confidence plus the endpoint that is configured now.
//! A correction made by hand is stored as confidence 1.0, so it reads as "you".

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use chrono::{DateTime, Duration as ChronoDuration, Local, SecondsFormat, Utc};
use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::config::categories::{ensure_default_categories_file, load_categories_file};
use secondbrain_core::error::SecondBrainError;
use secondbrain_core::extract::ingest_attachment;
use secondbrain_core::model::{ClassificationOutcome, ModelClient};
use secondbrain_core::search as core_search;
use secondbrain_core::store::{
    Attachment as CoreAttachment, Category as CoreCategory, Item as CoreItem,
    NewItem as CoreNewItem, Store as CoreStore, UpdateItem,
};

use crate::due;
use crate::rules::RuleClassifier;
use crate::settings::{Endpoint, Settings};

pub type Result<T> = std::result::Result<T, String>;

/// Every non-dismissed reminder, including ones already overdue. The core asks
/// for a lookahead window rather than offering "all", so the window asks for a
/// span wide enough that nothing real falls outside it.
fn all_reminders_span() -> (DateTime<Utc>, ChronoDuration) {
    (Utc::now(), ChronoDuration::days(365 * 50))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filter {
    All,
    Inbox,
    Due,
    Category(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassifiedBy {
    Model,
    Rules,
    User,
}

impl ClassifiedBy {
    pub fn label(&self) -> String {
        match self {
            ClassifiedBy::Model => "the model endpoint".to_string(),
            ClassifiedBy::Rules => "rules + keywords (no model endpoint)".to_string(),
            ClassifiedBy::User => "you".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Classification {
    pub category: String,
    pub confidence: f32,
    pub method: ClassifiedBy,
}

#[derive(Debug, Clone)]
pub struct AttachmentMeta {
    pub filename: String,
    pub mime: String,
    pub byte_size: u64,
    /// The content hash the core stores the blob under.
    pub rel_path: String,
    pub text_chars: usize,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub body: String,
    pub category: String,
    pub confidence: f32,
    pub classified_by: ClassifiedBy,
    pub source: String,
    pub created_at: String,
    pub updated_at: String,
    pub due_at: Option<String>,
    pub attachments: Vec<AttachmentMeta>,
}

impl Item {
    /// One line of body for a list row.
    pub fn preview(&self, max: usize) -> String {
        let flat = self
            .body
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if flat.chars().count() <= max {
            return flat;
        }
        let mut out: String = flat.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[derive(Debug, Clone)]
pub struct Hit {
    pub item_id: String,
    pub title: String,
    pub snippet: String,
}

#[derive(Debug, Clone)]
pub struct NewItem {
    pub body: String,
    pub title: Option<String>,
    pub category: Option<String>,
    pub due_at: Option<String>,
    pub attachment_paths: Vec<PathBuf>,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct DbHandle {
    pub path: PathBuf,
}

pub struct Store {
    pub data_dir: PathBuf,
    pub db: DbHandle,
    pub settings: Settings,
    pub categories: Vec<Category>,
    inner: CoreStore,
    paths: AppPaths,
    /// Extracted text keyed by content hash, filled as items are read.
    text_cache: RefCell<HashMap<String, String>>,
}

impl Store {
    /// Opens the library. There is deliberately no fallback: if the database
    /// cannot be opened, the caller has nothing honest to show and the app
    /// refuses to run.
    pub fn open_default() -> Result<Store> {
        let paths = AppPaths::resolve(None).map_err(|e| e.to_string())?;
        paths.ensure_dirs().map_err(|e| e.to_string())?;
        let specs_path = ensure_default_categories_file(&paths).map_err(|e| e.to_string())?;
        let specs = load_categories_file(&specs_path).map_err(|e| e.to_string())?;
        let inner = CoreStore::open(&paths).map_err(|e| e.to_string())?;
        inner.sync_categories(&specs).map_err(|e| e.to_string())?;
        let settings = Settings::load(paths.data_dir());
        let mut store = Store {
            data_dir: paths.data_dir().to_path_buf(),
            db: DbHandle {
                path: paths.database_path(),
            },
            settings,
            categories: Vec::new(),
            inner,
            paths,
            text_cache: RefCell::new(HashMap::new()),
        };
        store.reload_categories()?;
        Ok(store)
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    fn reload_categories(&mut self) -> Result<()> {
        let cats = self.inner.list_categories().map_err(|e| e.to_string())?;
        self.categories = cats
            .into_iter()
            .map(|c| Category {
                id: c.id,
                name: c.name,
            })
            .collect();
        Ok(())
    }

    fn core_categories(&self) -> Result<Vec<CoreCategory>> {
        self.inner.list_categories().map_err(|e| e.to_string())
    }

    fn category_name(&self, id: &str) -> String {
        self.categories
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Inbox".to_string())
    }

    fn category_id(&self, name: &str) -> Option<String> {
        self.categories
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
            .map(|c| c.id.clone())
    }

    // ---- reading -------------------------------------------------------

    /// Every non-dismissed reminder as `item_id -> due_at` in local time.
    fn due_map(&self) -> HashMap<String, String> {
        let (now, span) = all_reminders_span();
        let mut map = HashMap::new();
        if let Ok(rows) = self.inner.list_due_soon(now, span) {
            for r in rows {
                let effective = r.snoozed_until.as_deref().unwrap_or(&r.due_at);
                if let Ok(dt) = DateTime::parse_from_rfc3339(effective) {
                    map.insert(
                        r.item_id.clone(),
                        dt.with_timezone(&Local).to_rfc3339_opts(SecondsFormat::Secs, false),
                    );
                }
            }
        }
        map
    }

    fn view(&self, item: CoreItem, due: &HashMap<String, String>) -> Result<Item> {
        let attachments = self
            .inner
            .list_attachments_for_item(&item.id)
            .map_err(|e| e.to_string())?;
        {
            let mut cache = self.text_cache.borrow_mut();
            for a in &attachments {
                if let Some(text) = &a.extracted_text {
                    cache.insert(a.sha256.clone(), text.clone());
                }
            }
        }
        let meta: Vec<AttachmentMeta> = attachments
            .iter()
            .map(|a: &CoreAttachment| AttachmentMeta {
                filename: a.original_name.clone(),
                mime: a.mime_type.clone(),
                byte_size: a.size_bytes,
                rel_path: a.sha256.clone(),
                text_chars: a
                    .extracted_text
                    .as_ref()
                    .map(|t| t.chars().count())
                    .unwrap_or(0),
            })
            .collect();
        let confidence = item.category_confidence.unwrap_or(0.0) as f32;
        let classified_by = match item.category_confidence {
            Some(c) if c >= 0.999 => ClassifiedBy::User,
            Some(_) if self.settings.endpoint().is_some() => ClassifiedBy::Model,
            _ => ClassifiedBy::Rules,
        };
        let category = match &item.category_id {
            Some(id) => self.category_name(id),
            None => "Inbox".to_string(),
        };
        Ok(Item {
            id: item.id.clone(),
            title: item.title,
            body: item.body,
            category,
            confidence,
            classified_by,
            source: item.kind,
            created_at: item.created_at,
            updated_at: item.updated_at,
            due_at: due.get(&item.id).cloned(),
            attachments: meta,
        })
    }

    pub fn get_item(&self, id: &str) -> Result<Option<Item>> {
        let due = self.due_map();
        match self.inner.get_item(id) {
            Ok(item) => Ok(Some(self.view(item, &due)?)),
            Err(SecondBrainError::NotFound(_)) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn list_items(&self, filter: &Filter, _query: &str, limit: usize) -> Result<Vec<Item>> {
        let due = self.due_map();
        let rows = self
            .inner
            .list_items(limit, 0)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let item = self.view(row, &due)?;
            let keep = match filter {
                Filter::All => true,
                Filter::Inbox => item.category == "Inbox",
                Filter::Due => item.due_at.is_some(),
                Filter::Category(name) => &item.category == name,
            };
            if keep {
                out.push(item);
            }
        }
        Ok(out)
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Hit>> {
        let rows = core_search::keyword_search(&self.inner, query, limit)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for (item_id, snippet) in rows {
            let title = self
                .inner
                .get_item(&item_id)
                .map(|i| i.title)
                .unwrap_or_default();
            out.push(Hit {
                item_id,
                title,
                snippet,
            });
        }
        Ok(out)
    }

    pub fn total_items(&self) -> Result<i64> {
        let rows = self.inner.list_items(usize::MAX.min(100_000), 0).map_err(|e| e.to_string())?;
        Ok(rows.len() as i64)
    }

    /// Items with a reminder inside the next 24 hours, overdue ones included.
    pub fn due_count(&self) -> Result<i64> {
        let rows = self
            .inner
            .list_due_soon(Utc::now(), ChronoDuration::hours(24))
            .map_err(|e| e.to_string())?;
        Ok(rows.len() as i64)
    }

    pub fn counts_by_category(&self) -> Result<Vec<(String, i64)>> {
        let due = self.due_map();
        let rows = self
            .inner
            .list_items(100_000, 0)
            .map_err(|e| e.to_string())?;
        let mut counts: HashMap<String, i64> = HashMap::new();
        for row in rows {
            let item = self.view(row, &due)?;
            *counts.entry(item.category).or_insert(0) += 1;
        }
        Ok(counts.into_iter().collect())
    }

    /// Due inside the next `hours`, soonest first.
    pub fn upcoming(&self, hours: i64) -> Result<Vec<Item>> {
        let due = self.due_map();
        let rows = self
            .inner
            .list_due_soon(Utc::now(), ChronoDuration::hours(hours))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            if let Ok(core_item) = self.inner.get_item(&r.item_id) {
                out.push(self.view(core_item, &due)?);
            }
        }
        out.sort_by(|a, b| a.due_at.cmp(&b.due_at));
        Ok(out)
    }

    pub fn attachment_abs(&self, rel_path: &str) -> PathBuf {
        self.inner
            .get_blob_path(rel_path)
            .unwrap_or_else(|_| self.paths.attachments_dir().join(rel_path))
    }

    pub fn attachment_text(&self, rel_path: &str) -> Result<String> {
        if let Some(text) = self.text_cache.borrow().get(rel_path) {
            if !text.trim().is_empty() {
                return Ok(text.clone());
            }
        }
        let path = self.attachment_abs(rel_path);
        match secondbrain_core::extract::extract_pdf_text(&path) {
            Ok(text) => Ok(text),
            Err(e) => Err(e.to_string()),
        }
    }

    // ---- classifying ---------------------------------------------------

    fn prior(&self) -> HashMap<String, f32> {
        let mut prior: HashMap<String, f32> = HashMap::new();
        if let Ok(prefs) = self.inner.list_classification_preferences() {
            for p in prefs {
                let name = self.category_name(&p.category_id);
                *prior.entry(name).or_insert(0.0) += (p.weight as f32) * 0.5;
            }
        }
        prior
    }

    fn rules_verdict(&self, text: &str, cats: &[CoreCategory]) -> (Option<String>, f32) {
        if cats.is_empty() {
            return (None, 0.0);
        }
        let classifier = RuleClassifier::new(cats);
        let verdict = classifier.classify(text, &self.prior());
        (Some(verdict.category_id), verdict.confidence as f32)
    }

    /// Model first when one is configured and answers, rules otherwise. The
    /// method is returned so the UI can say which one decided.
    fn classify_text(&self, text: &str) -> (Option<String>, f32, ClassifiedBy) {
        let Ok(cats) = self.core_categories() else {
            return (None, 0.0, ClassifiedBy::Rules);
        };
        if cats.is_empty() {
            return (None, 0.0, ClassifiedBy::Rules);
        }
        if let Some(ep) = self.settings.endpoint() {
            if let Ok(client) = ModelClient::new(&self.settings.app_settings()) {
                let prefs = self
                    .inner
                    .list_classification_preferences()
                    .unwrap_or_default();
                if let Ok(ClassificationOutcome::Classified(result)) =
                    client.classify_item(text, &cats, &prefs)
                {
                    return (
                        Some(result.category_id),
                        result.confidence as f32,
                        ClassifiedBy::Model,
                    );
                }
            }
        }
        let (id, confidence) = self.rules_verdict(text, &cats);
        (id, confidence, ClassifiedBy::Rules)
    }

    pub fn preview_classification(&self, text: &str) -> Classification {
        let (id, confidence, method) = self.classify_text(text);
        let category = match id {
            Some(id) => self.category_name(&id),
            None => "Inbox".to_string(),
        };
        Classification {
            category,
            confidence,
            method,
        }
    }

    // ---- writing -------------------------------------------------------

    pub fn create_item(&self, new: NewItem) -> Result<Item> {
        let body = new.body.clone();
        let title = match new.title.clone() {
            Some(t) if !t.trim().is_empty() => t,
            _ => derive_title(&body, &new.attachment_paths),
        };
        let (category_id, confidence, _method) = match new.category.clone() {
            Some(name) => match self.category_id(&name) {
                Some(id) => (Some(id), 1.0, ClassifiedBy::User),
                None => (None, 0.0, ClassifiedBy::User),
            },
            None => self.classify_text(&format!("{title}\n{body}")),
        };
        let created = self
            .inner
            .create_item(CoreNewItem {
                title,
                body,
                source_url: None,
                kind: if new.source.trim().is_empty() {
                    "capture".to_string()
                } else {
                    new.source.clone()
                },
                category_id,
                category_confidence: if confidence > 0.0 {
                    Some(confidence as f64)
                } else {
                    None
                },
            })
            .map_err(|e| e.to_string())?;

        for path in &new.attachment_paths {
            ingest_attachment(&self.inner, &created.id, path).map_err(|e| e.to_string())?;
        }
        if let Some(due_text) = new.due_at.as_deref() {
            self.set_due_from_text(&created.id, due_text)?;
        }
        self.get_item(&created.id)?
            .ok_or_else(|| "the item could not be read back after saving".to_string())
    }

    pub fn delete_item(&self, id: &str) -> Result<()> {
        self.inner.delete_item(id).map_err(|e| e.to_string())
    }

    pub fn set_category(&self, id: &str, category_name: &str) -> Result<()> {
        let Some(cat_id) = self.category_id(category_name) else {
            return Err(format!("no category named {category_name}"));
        };
        self.inner
            .correct_item_category(id, &cat_id)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Replaces whatever reminder the item had with one at `due_text`.
    /// `None` when the field was blank, which means "no reminder".
    pub fn set_due_from_text(&self, id: &str, due_text: &str) -> Result<Option<String>> {
        if due_text.trim().is_empty() {
            self.clear_due(id)?;
            return Ok(None);
        }
        let parsed = match due::parse_user_input(due_text, Local::now()) {
            Some(dt) => dt,
            None => due::parse(due_text).ok_or_else(|| {
                "not a due time I understand. Try +2h, +30m, +3d, or 2026-01-04 09:30.".to_string()
            })?,
        };
        let utc = parsed.with_timezone(&Utc).to_rfc3339_opts(SecondsFormat::Secs, true);
        self.clear_due(id)?;
        self.inner
            .create_reminder(id, &utc)
            .map_err(|e| e.to_string())?;
        Ok(Some(parsed.to_rfc3339_opts(SecondsFormat::Secs, false)))
    }

    /// Dismisses every live reminder on the item.
    pub fn clear_due(&self, id: &str) -> Result<()> {
        let now = Utc::now();
        let rows = self
            .inner
            .list_reminders_for_item(id)
            .map_err(|e| e.to_string())?;
        for r in rows {
            if r.dismissed_at.is_none() {
                self.inner
                    .dismiss_reminder(&r.id, now)
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn snooze(&self, id: &str, minutes: i64) -> Result<()> {
        let now = Utc::now();
        let rows = self
            .inner
            .list_reminders_for_item(id)
            .map_err(|e| e.to_string())?;
        for r in rows {
            if r.dismissed_at.is_none() {
                self.inner
                    .snooze_reminder(&r.id, now, ChronoDuration::minutes(minutes))
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn reclassify_all(&self) -> Result<String> {
        if self.settings.endpoint().is_none() {
            return Ok("No model endpoint is set, so every item keeps its rules verdict. Nothing changed.".to_string());
        }
        let client = ModelClient::new(&self.settings.app_settings()).map_err(|e| e.to_string())?;
        let summary =
            secondbrain_core::model::reclassify_all(&self.inner, &client).map_err(|e| e.to_string())?;
        if summary.offline {
            return Ok(format!(
                "The model endpoint did not answer. Kept rules verdicts: {} unchanged, {} failed.",
                summary.skipped, summary.failed
            ));
        }
        Ok(format!(
            "Reclassified {} item(s); {} unchanged, {} failed.",
            summary.updated, summary.skipped, summary.failed
        ))
    }

    // ---- settings ------------------------------------------------------

    pub fn endpoint(&self) -> Option<Endpoint> {
        self.settings.endpoint()
    }

    pub fn set_endpoint(&mut self, endpoint: Option<Endpoint>) {
        if let Some(ep) = endpoint {
            self.settings.endpoint = ep.base;
            self.settings.model = ep.model;
            self.settings.timeout_ms = ep.timeout_ms;
        }
    }

    /// Re-reads what can change underneath the window (categories, settings).
    pub fn reload_settings(&mut self) {
        self.settings = Settings::load(&self.data_dir);
        let _ = self.reload_categories();
    }
}

fn derive_title(body: &str, attachments: &[PathBuf]) -> String {
    if let Some(line) = body.lines().map(str::trim).find(|l| !l.is_empty()) {
        let mut title: String = line.chars().take(90).collect();
        if line.chars().count() > 90 {
            title.push('…');
        }
        return title;
    }
    if let Some(path) = attachments.first() {
        if let Some(name) = path.file_name() {
            return name.to_string_lossy().to_string();
        }
    }
    "Untitled".to_string()
}

/// Is there a model at this endpoint? This is the only thing the window asks
/// the network directly, and only when the user presses Test.
pub fn probe_endpoint(ep: &Endpoint) -> std::result::Result<Vec<String>, String> {
    let settings = Settings {
        endpoint: ep.base.clone(),
        model: ep.model.clone(),
        timeout_ms: ep.timeout_ms,
        window: None,
    };
    let client = ModelClient::new(&settings.app_settings()).map_err(|e| e.to_string())?;
    let status = client.test_connection();
    if status.reachable {
        Ok(status.models)
    } else {
        Err(status
            .error
            .unwrap_or_else(|| format!("{} did not answer", ep.base)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_come_from_the_first_real_line() {
        assert_eq!(derive_title("\n\n  buy milk  \nand eggs", &[]), "buy milk");
        assert_eq!(derive_title("", &[PathBuf::from("/tmp/ticket.pdf")]), "ticket.pdf");
    }

    #[test]
    fn a_long_first_line_is_cut_with_an_ellipsis() {
        let long = "x".repeat(120);
        let title = derive_title(&long, &[]);
        assert!(title.ends_with('…'));
        assert_eq!(title.chars().count(), 91);
    }
}
