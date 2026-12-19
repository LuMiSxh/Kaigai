//! Optional second-stage local LLM translator (OpenAI-compatible API).
//!
//! Pairs Whisper's fast/accurate transcription (`transcribe` mode, including
//! `large-v3-turbo-q5_0`) with a dedicated local translation model such as
//! `TranslateGemma-4B`, `PLaMo-2-Translate`, or `Qwen3` served via `ollama`,
//! `llama-server`, `mlx_lm.server`, or LM Studio.

use std::{collections::VecDeque, time::Duration};

use serde::{Deserialize, Serialize};

use crate::settings::AppSettings;

const TRANSLATE_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_CONTEXT_PAIRS: usize = 2;

/// Blocking HTTP client for a local OpenAI-compatible `/chat/completions` server.
pub(super) struct LocalTranslator {
    client: reqwest::blocking::Client,
    endpoint: String,
    model: String,
    source_language: String,
    history: VecDeque<(String, String)>,
}

#[derive(Debug, Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    temperature: f32,
    max_tokens: u32,
    messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct ChatMessage {
    role: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessage,
}

impl LocalTranslator {
    /// Construct a translator when two-stage local LLM translation is enabled.
    ///
    /// # Errors
    /// Returns an error if the HTTP client cannot be created or endpoint/model are blank.
    pub(super) fn from_settings(settings: &AppSettings) -> Result<Option<Self>, String> {
        if settings.task != "translate" || settings.translation_backend != "local_llm" {
            return Ok(None);
        }
        let endpoint = normalize_endpoint(&settings.llm_endpoint)?;
        let model = settings.llm_model.trim();
        if model.is_empty() {
            return Err("local LLM model name cannot be empty".into());
        }
        let client = reqwest::blocking::Client::builder()
            .timeout(TRANSLATE_TIMEOUT)
            .build()
            .map_err(|error| format!("failed to build local translator client: {error}"))?;
        Ok(Some(Self {
            client,
            endpoint,
            model: model.to_owned(),
            source_language: settings.source_language.clone(),
            history: VecDeque::with_capacity(MAX_CONTEXT_PAIRS),
        }))
    }

    /// Translate one finalized utterance into English using recent context.
    /// Falls back to the original text on transient timeout/network error so
    /// subtitles never silently stall.
    pub(super) fn translate(&mut self, source_text: &str) -> String {
        let trimmed = source_text.trim();
        if trimmed.is_empty() {
            return String::new();
        }
        let messages = build_messages(&self.source_language, &self.history, trimmed);
        let request = ChatRequest {
            model: &self.model,
            temperature: 0.1,
            max_tokens: 160,
            messages,
        };
        let url = format!("{}/chat/completions", self.endpoint);
        let response = match self.client.post(&url).json(&request).send() {
            Ok(resp) if resp.status().is_success() => resp,
            Ok(resp) => {
                tracing::warn!(
                    status = resp.status().as_u16(),
                    endpoint = %self.endpoint,
                    "local LLM translation returned error status; falling back to source text"
                );
                return trimmed.to_owned();
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    endpoint = %self.endpoint,
                    "local LLM translation failed; falling back to source text"
                );
                return trimmed.to_owned();
            }
        };

        let parsed: ChatResponse = match response.json() {
            Ok(parsed) => parsed,
            Err(error) => {
                tracing::warn!(%error, "could not parse local LLM translation response");
                return trimmed.to_owned();
            }
        };
        let Some(raw) = parsed
            .choices
            .first()
            .map(|choice| choice.message.content.as_str())
        else {
            return trimmed.to_owned();
        };
        let cleaned = clean_translation(raw);
        if cleaned.is_empty() {
            return trimmed.to_owned();
        }
        if self.history.len() >= MAX_CONTEXT_PAIRS {
            self.history.pop_front();
        }
        self.history
            .push_back((trimmed.to_owned(), cleaned.clone()));
        cleaned
    }
}

/// Probe a configured local OpenAI-compatible server with a tiny translation request.
///
/// # Errors
/// Returns an actionable error message if the endpoint is unreachable or rejects the model.
pub async fn test_connection(endpoint: &str, model: &str) -> Result<String, String> {
    let endpoint = normalize_endpoint(endpoint)?;
    let model = model.trim();
    if model.is_empty() {
        return Err("Enter a local model name (for example `translategemma:4b`).".into());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|error| format!("failed to build HTTP client: {error}"))?;
    let request = ChatRequest {
        model,
        temperature: 0.0,
        max_tokens: 32,
        messages: build_messages("ja", &VecDeque::new(), "こんにちは"),
    };
    let url = format!("{endpoint}/chat/completions");
    let response = client
        .post(&url)
        .json(&request)
        .send()
        .await
        .map_err(|error| format!("Could not reach {url}: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let detail = body.lines().next().unwrap_or("").trim();
        return Err(format!(
            "Local LLM returned HTTP {} for `{model}`{}.",
            status.as_u16(),
            if detail.is_empty() {
                String::new()
            } else {
                format!(": {detail}")
            }
        ));
    }
    let parsed: ChatResponse = response
        .json()
        .await
        .map_err(|error| format!("Invalid OpenAI-compatible response: {error}"))?;
    let sample = parsed
        .choices
        .first()
        .map_or_default(|choice| clean_translation(&choice.message.content));
    Ok(format!("Connected to `{model}` (sample: \"{sample}\")."))
}

fn normalize_endpoint(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Local LLM endpoint URL cannot be empty.".into());
    }
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("Local LLM endpoint must start with http:// or https://.".into());
    }
    Ok(trimmed.to_owned())
}

fn build_messages(
    source_language: &str,
    history: &VecDeque<(String, String)>,
    utterance: &str,
) -> Vec<ChatMessage> {
    let language_label = match source_language {
        "ja" => "Japanese",
        "ko" => "Korean",
        "zh" => "Chinese",
        "en" => "English",
        _ => "spoken",
    };
    let mut messages = Vec::with_capacity(2 + history.len() * 2);
    messages.push(ChatMessage {
        role: "system".into(),
        content: format!(
            "Translate live {language_label} stream speech into concise, natural English subtitles. \
             Output ONLY the English translation on one line. Do not add notes, quotes, or explanations."
        ),
    });
    for (src, dst) in history {
        messages.push(ChatMessage {
            role: "user".into(),
            content: src.clone(),
        });
        messages.push(ChatMessage {
            role: "assistant".into(),
            content: dst.clone(),
        });
    }
    messages.push(ChatMessage {
        role: "user".into(),
        content: utterance.to_owned(),
    });
    messages
}

fn clean_translation(raw: &str) -> String {
    // Strip reasoning blocks emitted by thinking models (e.g. `<think>...</think>`).
    let without_think = match raw.find("</think>") {
        Some(end) => &raw[end + "</think>".len()..],
        None => raw,
    };
    let joined = without_think
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    joined
        .trim()
        .trim_matches('"')
        .trim_matches('「')
        .trim_matches('」')
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_context_messages_with_recent_pairs() {
        let mut history = VecDeque::new();
        history.push_back(("おはよう".into(), "Good morning".into()));
        let messages = build_messages("ja", &history, "今日はゲームしよう");
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0].role, "system");
        assert!(messages[0].content.contains("Japanese"));
        assert_eq!(messages[1].content, "おはよう");
        assert_eq!(messages[2].content, "Good morning");
        assert_eq!(messages[3].content, "今日はゲームしよう");
    }

    #[test]
    fn cleans_think_tags_quotes_and_newlines() {
        let raw = "<think>translating casual speech</think>\n\"Let's play a game today!\"\n";
        assert_eq!(clean_translation(raw), "Let's play a game today!");
    }

    #[test]
    fn rejects_invalid_endpoints() {
        assert!(normalize_endpoint("").is_err());
        assert!(normalize_endpoint("localhost:11434").is_err());
        assert_eq!(
            normalize_endpoint("http://127.0.0.1:11434/v1/").as_deref(),
            Ok("http://127.0.0.1:11434/v1")
        );
    }
}
