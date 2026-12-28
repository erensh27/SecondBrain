//! Blocking OpenAI-compatible local model client and batch reclassification.

use std::fmt;
use std::time::{Duration, Instant};

use reqwest::blocking::Client;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

use crate::config::AppSettings;
use crate::error::{Result, SecondBrainError};
use crate::store::{Category, ClassificationPreference, Store, UpdateItem};

/// Result of checking reachability of a local model endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionStatus {
    pub reachable: bool,
    pub latency_ms: Option<u64>,
    pub models: Vec<String>,
    pub error: Option<String>,
}

/// Successful classification mapped to a configured user category.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassificationResult {
    pub category_id: String,
    pub category_name: String,
    pub confidence: f64,
    pub rationale: String,
}

/// Outcome of attempting to classify an item via the local model.
#[derive(Debug, Clone, PartialEq)]
pub enum ClassificationOutcome {
    Classified(ClassificationResult),
    Unavailable { reason: String },
}

/// Summary returned by [`reclassify_all`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReclassifySummary {
    pub updated: usize,
    pub skipped: usize,
    pub failed: usize,
    pub offline: bool,
}

/// Blocking client for an OpenAI-compatible local model server.
pub struct ModelClient {
    base_url: String,
    chat_model: Option<String>,
    embedding_model: Option<String>,
    api_key: Option<String>,
    client: Client,
}

impl fmt::Debug for ModelClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelClient")
            .field("base_url", &self.base_url)
            .field("chat_model", &self.chat_model)
            .field("embedding_model", &self.embedding_model)
            .field(
                "api_key",
                &self.api_key.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

impl ModelClient {
    /// Builds a new [`ModelClient`] from validated [`AppSettings`].
    pub fn new(settings: &AppSettings) -> Result<Self> {
        settings.validate()?;
        let base_url = settings.base_url.trim().trim_end_matches('/').to_string();
        let client = Client::builder()
            .timeout(Duration::from_millis(settings.timeout_ms))
            .build()
            .map_err(|err| SecondBrainError::Model(format!("failed to build HTTP client: {err}")))?;
        Ok(Self {
            base_url,
            chat_model: settings.chat_model.clone(),
            embedding_model: settings.embedding_model.clone(),
            api_key: settings.api_key.clone(),
            client,
        })
    }

    /// Probes `GET {base_url}/v1/models` and reports reachability, latency, and models.
    pub fn test_connection(&self) -> ConnectionStatus {
        let url = format!("{}/v1/models", self.base_url);
        let start = Instant::now();
        let mut req = self.client.get(&url);
        if let Some(key) = &self.api_key {
            req = req.bearer_auth(key);
        }

        let response = match req.send() {
            Ok(resp) => resp,
            Err(err) => {
                return ConnectionStatus {
                    reachable: false,
                    latency_ms: None,
                    models: Vec::new(),
                    error: Some(format!("Unable to reach model endpoint: {err}")),
                };
            }
        };

        let latency_ms = Some(start.elapsed().as_millis() as u64);
        let status = response.status();
        if !status.is_success() {
            return ConnectionStatus {
                reachable: false,
                latency_ms,
                models: Vec::new(),
                error: Some(format!("Model endpoint returned HTTP {status}")),
            };
        }

        let parsed: ModelsResponse = match response.json() {
            Ok(body) => body,
            Err(err) => {
                return ConnectionStatus {
                    reachable: false,
                    latency_ms,
                    models: Vec::new(),
                    error: Some(format!("Failed to parse models response: {err}")),
                };
            }
        };

        ConnectionStatus {
            reachable: true,
            latency_ms,
            models: parsed.data.into_iter().map(|m| m.id).collect(),
            error: None,
        }
    }

    /// Classifies `text` into one of `categories`, incorporating `preferences` as hints.
    ///
    /// Returns [`ClassificationOutcome::Unavailable`] on transport/connect/timeout failures.
    pub fn classify_item(
        &self,
        text: &str,
        categories: &[Category],
        preferences: &[ClassificationPreference],
    ) -> Result<ClassificationOutcome> {
        if categories.is_empty() {
            return Err(SecondBrainError::Config(
                "cannot classify without at least one configured category".to_string(),
            ));
        }

        let prompt = build_classification_prompt(text, categories, preferences);
        let payload = ChatCompletionRequest {
            model: self.chat_model.as_deref().unwrap_or("default"),
            messages: vec![
                ChatMessage {
                    role: "system",
                    content: "You classify personal knowledge items into one exact user-configured category. Respond ONLY with a JSON object containing keys: category (string), confidence (number 0.0 to 1.0), rationale (string).".to_string(),
                },
                ChatMessage {
                    role: "user",
                    content: prompt,
                },
            ],
            temperature: 0.0,
        };

        let url = format!("{}/v1/chat/completions", self.base_url);
        let mut req = self.client.post(&url).json(&payload);
        if let Some(key) = &self.api_key {
            req = req.bearer_auth(key);
        }

        let response = match req.send() {
            Ok(resp) => resp,
            Err(err) => {
                return Ok(ClassificationOutcome::Unavailable {
                    reason: format!("model endpoint unavailable: {err}"),
                });
            }
        };

        if !response.status().is_success() {
            return Err(model_http_error(response.status()));
        }

        let parsed: ChatCompletionResponse = response
            .json()
            .map_err(|err| SecondBrainError::Model(format!("invalid chat response JSON: {err}")))?;

        let raw_content = parsed
            .choices
            .first()
            .map(|c| c.message.content.as_str())
            .ok_or_else(|| SecondBrainError::Model("chat response contained no choices".to_string()))?;

        let json_slice = extract_json_object(raw_content);
        let classification: RawClassification = serde_json::from_str(json_slice).map_err(|err| {
            SecondBrainError::Model(format!("failed to parse classification JSON: {err}"))
        })?;

        if !classification.confidence.is_finite()
            || !(0.0..=1.0).contains(&classification.confidence)
        {
            return Err(SecondBrainError::Model(format!(
                "invalid confidence value: {}",
                classification.confidence
            )));
        }

        let target = classification.category.trim();
        let matched = categories
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(target))
            .ok_or_else(|| {
                SecondBrainError::Model(format!(
                    "model returned unknown category '{target}'"
                ))
            })?;

        Ok(ClassificationOutcome::Classified(ClassificationResult {
            category_id: matched.id.clone(),
            category_name: matched.name.clone(),
            confidence: classification.confidence,
            rationale: classification.rationale,
        }))
    }

    /// Computes embeddings for `texts` via `POST {base_url}/v1/embeddings`.
    ///
    /// Empty input returns `Ok(Vec::new())` without making an HTTP request.
    pub fn embed_texts(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }

        let url = format!("{}/v1/embeddings", self.base_url);
        let payload = EmbeddingsRequest {
            model: self.embedding_model.as_deref().unwrap_or("default"),
            input: texts,
        };

        let mut req = self.client.post(&url).json(&payload);
        if let Some(key) = &self.api_key {
            req = req.bearer_auth(key);
        }

        let response = req
            .send()
            .map_err(|err| SecondBrainError::Model(format!("embedding request failed: {err}")))?;

        if !response.status().is_success() {
            return Err(model_http_error(response.status()));
        }

        let mut parsed: EmbeddingsResponse = response
            .json()
            .map_err(|err| SecondBrainError::Model(format!("invalid embeddings JSON: {err}")))?;

        if parsed.data.len() != texts.len() {
            return Err(SecondBrainError::Model(format!(
                "embeddings count mismatch: expected {}, got {}",
                texts.len(),
                parsed.data.len()
            )));
        }

        parsed.data.sort_by_key(|entry| entry.index);
        Ok(parsed.data.into_iter().map(|entry| entry.embedding).collect())
    }
}

/// Reclassifies all items in `store` using `client`, respecting stored preferences.
///
/// If the model endpoint goes offline, stops issuing requests immediately, sets
/// `offline: true`, counts remaining items as `skipped`, and preserves existing categories.
pub fn reclassify_all(store: &Store, client: &ModelClient) -> Result<ReclassifySummary> {
    let categories = store.list_categories()?;
    if categories.is_empty() {
        return Err(SecondBrainError::Config(
            "cannot reclassify without at least one configured category".to_string(),
        ));
    }
    let preferences = store.list_classification_preferences()?;

    let mut summary = ReclassifySummary {
        updated: 0,
        skipped: 0,
        failed: 0,
        offline: false,
    };

    const BATCH_SIZE: usize = 100;
    let mut offset = 0usize;

    loop {
        let items = store.list_items(BATCH_SIZE, offset)?;
        if items.is_empty() {
            break;
        }
        let batch_len = items.len();
        offset += batch_len;

        for (idx, item) in items.iter().enumerate() {
            let mut text = format!("Title: {}\nBody: {}", item.title, item.body);
            if let Some(url) = &item.source_url {
                text.push_str(&format!("\nURL: {url}"));
            }
            text.push_str(&format!("\nKind: {}", item.kind));

            match client.classify_item(&text, &categories, &preferences) {
                Ok(ClassificationOutcome::Classified(res)) => {
                    store.update_item(
                        &item.id,
                        UpdateItem {
                            category_id: Some(Some(res.category_id)),
                            category_confidence: Some(Some(res.confidence)),
                            ..Default::default()
                        },
                    )?;
                    summary.updated += 1;
                }
                Ok(ClassificationOutcome::Unavailable { .. }) => {
                    summary.offline = true;
                    summary.skipped += batch_len - idx;
                    // Count any additional items beyond the current batch.
                    loop {
                        let rest = store.list_items(BATCH_SIZE, offset)?;
                        if rest.is_empty() {
                            break;
                        }
                        summary.skipped += rest.len();
                        offset += rest.len();
                    }
                    return Ok(summary);
                }
                Err(_) => {
                    summary.failed += 1;
                }
            }
        }

        if batch_len < BATCH_SIZE {
            break;
        }
    }

    Ok(summary)
}

fn build_classification_prompt(
    text: &str,
    categories: &[Category],
    preferences: &[ClassificationPreference],
) -> String {
    let mut prompt = String::from("Allowed categories:\n");
    for cat in categories {
        prompt.push_str(&format!("- {}: {}", cat.name, cat.description));
        if !cat.examples.is_empty() {
            prompt.push_str(&format!(" (examples: {})", cat.examples.join("; ")));
        }
        prompt.push('\n');
    }

    if !preferences.is_empty() {
        prompt.push_str("\nUser preference hints:\n");
        for pref in preferences {
            if let Some(cat) = categories.iter().find(|c| c.id == pref.category_id) {
                prompt.push_str(&format!(
                    "- signal '{}' prefers '{}' (weight {:.1})\n",
                    pref.signal, cat.name, pref.weight
                ));
            }
        }
    }

    prompt.push_str("\nItem to classify:\n");
    prompt.push_str(text);
    prompt
}

fn extract_json_object(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```json") {
        if let Some(end) = rest.rfind("```") {
            return rest[..end].trim();
        }
    } else if let Some(rest) = trimmed.strip_prefix("```") {
        if let Some(end) = rest.rfind("```") {
            return rest[..end].trim();
        }
    }
    trimmed
}

fn model_http_error(status: StatusCode) -> SecondBrainError {
    SecondBrainError::Model(format!("model endpoint returned HTTP {status}"))
}

#[derive(Deserialize)]
struct ModelsResponse {
    data: Vec<ModelEntry>,
}

#[derive(Deserialize)]
struct ModelEntry {
    id: String,
}

#[derive(Serialize)]
struct ChatCompletionRequest<'a> {
    model: &'a str,
    messages: Vec<ChatMessage<'a>>,
    temperature: f32,
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: String,
}

#[derive(Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatChoiceMessage,
}

#[derive(Deserialize)]
struct ChatChoiceMessage {
    content: String,
}

#[derive(Deserialize)]
struct RawClassification {
    category: String,
    confidence: f64,
    #[serde(default)]
    rationale: String,
}

#[derive(Serialize)]
struct EmbeddingsRequest<'a> {
    model: &'a str,
    input: &'a [String],
}

#[derive(Deserialize)]
struct EmbeddingsResponse {
    data: Vec<EmbeddingEntry>,
}

#[derive(Deserialize)]
struct EmbeddingEntry {
    index: usize,
    embedding: Vec<f32>,
}
