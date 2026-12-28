//! Category assignment.
//!
//! Two paths, in this order:
//!
//! 1. `model` - an OpenAI-compatible endpoint, if the user configured one and it
//!    answers. The UI shows the model's own name for the answer.
//! 2. `rules` - a deterministic fallback: weighted keyword and bigram scoring over
//!    `categories.yaml`, plus whatever the user has corrected before. It needs no
//!    network and always produces the same answer for the same input.
//!
//! The fallback is a small text scorer, not a model, and the UI labels it that way.

use std::collections::HashMap;

use secondbrain_core::store::Category;

/// What the shell decided, and what decided it.
#[derive(Debug, Clone)]
pub struct Verdict {
    pub category_id: String,
    pub category_name: String,
    pub confidence: f64,
}



const STOPWORDS: &[&str] = &[
    "the", "a", "an", "and", "or", "but", "if", "then", "for", "to", "of", "in", "on", "at",
    "by", "with", "from", "as", "is", "are", "was", "were", "be", "been", "it", "this", "that",
    "these", "those", "my", "me", "i", "you", "we", "he", "she", "they", "them", "our", "your",
    "do", "does", "did", "so", "up", "out", "about", "into", "over", "after", "before", "again",
    "some", "any", "all", "just", "can", "will", "would", "should", "could", "have", "has", "had",
    "not", "no", "yes", "get", "got", "make", "made", "need", "want", "there", "here", "when",
    "what", "who", "how", "why", "next", "new", "one", "two", "very", "much", "more", "also",
];

/// Lowercase word tokens, stopwords removed, with a deliberately crude plural
/// stemmer. Crude is fine: it only has to line up a note's words with a category's
/// words, and it never touches the stored text.
pub fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            cur.extend(ch.to_lowercase());
        } else if !cur.is_empty() {
            push_token(&mut out, &cur);
            cur.clear();
        }
    }
    if !cur.is_empty() {
        push_token(&mut out, &cur);
    }
    out
}

fn push_token(out: &mut Vec<String>, raw: &str) {
    if raw.len() < 2 || STOPWORDS.contains(&raw) {
        return;
    }
    out.push(stem(raw));
}

fn stem(w: &str) -> String {
    let mut s = w.to_string();
    for suffix in ["ing", "ers", "er", "ies", "es", "ed", "s"] {
        if s.len() > suffix.len() + 3 && s.ends_with(suffix) {
            if suffix == "ies" {
                s.truncate(s.len() - 3);
                s.push('y');
            } else {
                s.truncate(s.len() - suffix.len());
            }
            break;
        }
    }
    s
}

fn bigrams(tokens: &[String]) -> Vec<String> {
    tokens.windows(2).map(|w| format!("{} {}", w[0], w[1])).collect()
}

/// A category turned into a weighted bag of words.
struct Profile {
    id: String,
    name: String,
    unigrams: HashMap<String, f32>,
    bigrams: HashMap<String, f32>,
}

/// The deterministic fallback classifier.
pub struct RuleClassifier {
    profiles: Vec<Profile>,
}

impl RuleClassifier {
    pub fn new(cats: &[Category]) -> RuleClassifier {
        let mut profiles = Vec::new();
        for c in cats {
            let mut unigrams: HashMap<String, f32> = HashMap::new();
            let mut bigrams_map: HashMap<String, f32> = HashMap::new();
            for t in tokenize(&c.name) {
                *unigrams.entry(t).or_insert(0.0) += 4.0;
            }
            for t in tokenize(&c.description) {
                *unigrams.entry(t).or_insert(0.0) += 1.0;
            }
            for ex in &c.examples {
                let toks = tokenize(ex);
                for t in &toks {
                    *unigrams.entry(t.clone()).or_insert(0.0) += 2.0;
                }
                for b in bigrams(&toks) {
                    *bigrams_map.entry(b).or_insert(0.0) += 3.0;
                }
            }
            profiles.push(Profile {
                id: c.id.clone(),
                name: c.name.clone(),
                unigrams,
                bigrams: bigrams_map,
            });
        }
        RuleClassifier { profiles }
    }

    pub fn category_names(&self) -> Vec<String> {
        self.profiles.iter().map(|p| p.name.clone()).collect()
    }

    /// Raw per-category scores for a piece of text. Exposed so the UI can show
    /// the runners-up and so the tests can assert on them.
    pub fn scores(&self, text: &str, prior: &HashMap<String, f32>) -> Vec<(String, f32)> {
        let toks = tokenize(text);
        let bigs = bigrams(&toks);
        let n_cats = self.profiles.len().max(1) as f32;

        // Document frequency over categories, for an inverse-document-frequency
        // weight: a word that appears in every category's profile says nothing.
        let mut df: HashMap<&str, f32> = HashMap::new();
        for p in &self.profiles {
            for t in p.unigrams.keys() {
                *df.entry(t.as_str()).or_insert(0.0) += 1.0;
            }
        }
        let idf = |t: &str| -> f32 {
            let d = *df.get(t).unwrap_or(&0.0);
            (1.0 + n_cats / (1.0 + d)).ln()
        };

        let mut out = Vec::new();
        for p in &self.profiles {
            let mut score = 0.0f32;
            for t in &toks {
                if let Some(w) = p.unigrams.get(t) {
                    score += w * idf(t);
                }
            }
            for b in &bigs {
                if let Some(w) = p.bigrams.get(b) {
                    score += w * 1.5;
                }
            }
            if let Some(bonus) = prior.get(&p.name) {
                score += bonus;
            }
            out.push((p.name.clone(), score));
        }
        out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        out
    }

    /// Softmax-free confidence: the winner's share of the total score, damped when
    /// the absolute evidence is thin. A note whose words match nothing scores 0.0,
    /// which the UI shows as "no signal" instead of pretending to be sure.
    pub fn classify(&self, text: &str, prior: &HashMap<String, f32>) -> Verdict {
        let scores = self.scores(text, prior);
        let total: f32 = scores.iter().map(|(_, s)| s.max(0.0)).sum();
        let (top_name, top_score) = scores
            .first()
            .cloned()
            .unwrap_or_else(|| (String::from(""), 0.0));
        if top_score <= 0.0 || total <= 0.0 {
            let fallback = self
                .profiles
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case("inbox"))
                .or_else(|| self.profiles.first());
            return Verdict {
                category_id: fallback.map(|p| p.id.clone()).unwrap_or_default(),
                category_name: fallback.map(|p| p.name.clone()).unwrap_or_default(),
                confidence: 0.0,
            };
        }
        let share = top_score / total;
        let evidence = (top_score / 12.0).min(1.0);
        let profile = self.profiles.iter().find(|p| p.name == top_name);
        Verdict {
            category_id: profile.map(|p| p.id.clone()).unwrap_or_default(),
            category_name: top_name,
            confidence: (share * (0.55 + 0.45 * evidence)).clamp(0.0, 0.99) as f64,
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn cats() -> Vec<Category> {
        vec![
            Category {
                id: "c-inbox".into(),
                name: "Inbox".into(),
                description: "Unsorted thoughts.".into(),
                examples: vec!["random thought".into()],
                color: None,
                created_at: String::new(),
                updated_at: String::new(),
            },
            Category {
                id: "c-travel".into(),
                name: "Travel".into(),
                description: "Tickets, itineraries, bookings and trip plans.".into(),
                examples: vec![
                    "train ticket delhi january".into(),
                    "flight to bangalore next month".into(),
                ],
                color: None,
                created_at: String::new(),
                updated_at: String::new(),
            },
        ]
    }

    #[test]
    fn a_ticket_lands_in_travel_with_a_confidence() {
        let r = RuleClassifier::new(&cats());
        let v = r.classify("train ticket delhi january coach B4", &HashMap::new());
        assert_eq!(v.category_id, "c-travel");
        assert!(v.confidence > 0.0 && v.confidence < 1.0);
    }

    #[test]
    fn a_note_that_matches_nothing_goes_to_inbox_with_no_confidence() {
        let r = RuleClassifier::new(&cats());
        let v = r.classify("qqq zzz", &HashMap::new());
        assert_eq!(v.category_id, "c-inbox");
        assert_eq!(v.confidence, 0.0);
    }
}
