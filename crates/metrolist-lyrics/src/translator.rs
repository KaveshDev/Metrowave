use serde_json::{Value, json};

use crate::error::{LyricsError, Result};
use crate::models::{AiProtocol, AiProviderGroup, AiProviderPreset, LyricsAiResult};

pub const DEFAULT_LYRICS_AI_MODEL: &str = "qwen/qwen3.7-flash";
pub const FREE_LYRICS_AI_MODEL: &str = "google/gemma-4-26b-a4b-it:free";

pub const AI_PROVIDER_PRESETS: &[AiProviderPreset] = &[
    AiProviderPreset {
        id: "OpenRouter",
        group: AiProviderGroup::Gateway,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://openrouter.ai/api/v1/chat/completions",
        default_model: DEFAULT_LYRICS_AI_MODEL,
        supports_oauth: true,
        keyless: false,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "OpenCodeZen",
        group: AiProviderGroup::Gateway,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://opencode.ai/zen/v1/chat/completions",
        default_model: "deepseek-v4-flash",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "OpenCodeGo",
        group: AiProviderGroup::Gateway,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://opencode.ai/zen/go/v1/chat/completions",
        default_model: "glm-5.3-flash",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "Kilo",
        group: AiProviderGroup::Gateway,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://ai-gateway.kilo.ai/api/v1/chat/completions",
        default_model: "kilo-auto/free",
        supports_oauth: false,
        keyless: true,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "Groq",
        group: AiProviderGroup::Gateway,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://api.groq.com/openai/v1/chat/completions",
        default_model: "openai/gpt-oss-20b",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "OpenAI",
        group: AiProviderGroup::Direct,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://api.openai.com/v1/chat/completions",
        default_model: "gpt-6-luna",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "Anthropic",
        group: AiProviderGroup::Direct,
        protocol: AiProtocol::Anthropic,
        endpoint: "https://api.anthropic.com/v1/messages",
        default_model: "claude-haiku-5-5",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "Gemini",
        group: AiProviderGroup::Direct,
        protocol: AiProtocol::Gemini,
        endpoint: "https://generativelanguage.googleapis.com/v1beta/models/gemini-flash-lite-latest:generateContent",
        default_model: "gemini-flash-lite-latest",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "XAi",
        group: AiProviderGroup::Direct,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://api.x.ai/v1/chat/completions",
        default_model: "grok-build-0.1",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "Mistral",
        group: AiProviderGroup::Direct,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://api.mistral.ai/v1/chat/completions",
        default_model: "mistral-small-latest",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "DeepSeek",
        group: AiProviderGroup::Direct,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://api.deepseek.com/v1/chat/completions",
        default_model: "deepseek-flash",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "Perplexity",
        group: AiProviderGroup::Direct,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://api.perplexity.ai/chat/completions",
        default_model: "sonar",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "OpenAI-compatible",
        group: AiProviderGroup::Custom,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://api.openai.com/v1/chat/completions",
        default_model: "",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: true,
    },
    AiProviderPreset {
        id: "Anthropic-compatible",
        group: AiProviderGroup::Custom,
        protocol: AiProtocol::Anthropic,
        endpoint: "https://api.anthropic.com/v1/messages",
        default_model: "",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: true,
    },
    AiProviderPreset {
        id: "Gemini-compatible",
        group: AiProviderGroup::Custom,
        protocol: AiProtocol::Gemini,
        endpoint: "https://generativelanguage.googleapis.com/v1beta/models/gemini-flash-lite-latest:generateContent",
        default_model: "",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: true,
    },
    AiProviderPreset {
        id: "DeepL",
        group: AiProviderGroup::Service,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://api-free.deepl.com/v2/translate",
        default_model: "",
        supports_oauth: false,
        keyless: false,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "DeepL (keyless)",
        group: AiProviderGroup::Service,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://www2.deepl.com/jsonrpc",
        default_model: "",
        supports_oauth: false,
        keyless: true,
        editable_endpoint: false,
    },
    AiProviderPreset {
        id: "Google Translate",
        group: AiProviderGroup::Service,
        protocol: AiProtocol::OpenAi,
        endpoint: "https://translate.googleapis.com/translate_a/single",
        default_model: "",
        supports_oauth: false,
        keyless: true,
        editable_endpoint: false,
    },
];

pub fn find_provider_preset(id: &str) -> Option<&'static AiProviderPreset> {
    let resolved = if id == "Custom" {
        "OpenAI-compatible"
    } else {
        id
    };
    AI_PROVIDER_PRESETS.iter().find(|p| p.id == resolved)
}

/// Async client for lyrics translation across Google Translate, DeepL, and OpenAI/Anthropic/Gemini APIs.
pub struct LyricsTranslationClient {
    http: reqwest::Client,
}

impl LyricsTranslationClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn translate_lines(
        &self,
        lines: &[String],
        provider: &str,
        target_language: &str,
        mode: &str,
        api_key: &str,
        custom_endpoint: &str,
        model: &str,
    ) -> Result<LyricsAiResult> {
        if lines.is_empty() {
            return Ok(LyricsAiResult {
                translated_lines: Some(Vec::new()),
                romanized_lines: None,
            });
        }
        if provider == "Google Translate" {
            return self.translate_google(lines, target_language).await;
        }
        if provider == "DeepL" && !api_key.is_empty() {
            return self.translate_deepl(lines, target_language, api_key).await;
        }
        self.translate_ai(
            lines,
            provider,
            target_language,
            mode,
            api_key,
            custom_endpoint,
            model,
        )
        .await
    }

    async fn translate_google(
        &self,
        lines: &[String],
        target_language: &str,
    ) -> Result<LyricsAiResult> {
        let joined = lines.join("\n");
        let url = format!(
            "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}",
            urlencoding::encode(target_language),
            urlencoding::encode(&joined),
        );
        let resp = self.http.get(&url).send().await?;
        let val: Value = resp.json().await?;
        let mut translated = String::new();
        if let Some(arr) = val.get(0).and_then(Value::as_array) {
            for seg in arr {
                if let Some(part) = seg.get(0).and_then(Value::as_str) {
                    translated.push_str(part);
                }
            }
        }
        let split: Vec<String> = translated.lines().map(str::to_string).collect();
        Ok(LyricsAiResult {
            translated_lines: Some(align_line_count(lines.len(), split)),
            romanized_lines: None,
        })
    }

    async fn translate_deepl(
        &self,
        lines: &[String],
        target_language: &str,
        api_key: &str,
    ) -> Result<LyricsAiResult> {
        let endpoint = if api_key.ends_with(":fx") {
            "https://api-free.deepl.com/v2/translate"
        } else {
            "https://api.deepl.com/v2/translate"
        };
        let resp = self
            .http
            .post(endpoint)
            .header("Authorization", format!("DeepL-Auth-Key {api_key}"))
            .json(&json!({
                "text": lines,
                "target_lang": target_language.to_ascii_uppercase(),
            }))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(LyricsError::Invalid(format!(
                "DeepL returned HTTP {}",
                resp.status()
            )));
        }
        let val: Value = resp.json().await?;
        let out: Vec<String> = val
            .get("translations")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| t.get("text").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        Ok(LyricsAiResult {
            translated_lines: Some(align_line_count(lines.len(), out)),
            romanized_lines: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn translate_ai(
        &self,
        lines: &[String],
        provider: &str,
        target_language: &str,
        mode: &str,
        api_key: &str,
        custom_endpoint: &str,
        model: &str,
    ) -> Result<LyricsAiResult> {
        let preset = find_provider_preset(provider);
        let endpoint = if !custom_endpoint.trim().is_empty() {
            custom_endpoint.trim().to_string()
        } else if let Some(p) = preset {
            p.endpoint.to_string()
        } else {
            return Err(LyricsError::Invalid(format!(
                "Unknown AI provider `{provider}`"
            )));
        };
        let protocol = preset.map(|p| p.protocol).unwrap_or(AiProtocol::OpenAi);
        let chosen_model = if model.trim().is_empty() {
            preset
                .map(|p| p.default_model)
                .unwrap_or(DEFAULT_LYRICS_AI_MODEL)
        } else {
            model.trim()
        };

        let prompt = format!(
            "Translate the following {} lyric lines into {target_language} ({mode} style). \
             Return a JSON array of exactly {} strings preserving line order and keeping instrumental lines empty:\n{}",
            lines.len(),
            lines.len(),
            serde_json::to_string(lines)?
        );

        let content_text = match protocol {
            AiProtocol::OpenAi => {
                let mut req = self.http.post(&endpoint).json(&json!({
                    "model": chosen_model,
                    "messages": [{ "role": "user", "content": prompt }],
                    "temperature": 0.2
                }));
                if !api_key.is_empty() {
                    req = req.header("Authorization", format!("Bearer {api_key}"));
                }
                let val: Value = req.send().await?.json().await?;
                val.pointer("/choices/0/message/content")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            }
            AiProtocol::Anthropic => {
                let val: Value = self
                    .http
                    .post(&endpoint)
                    .header("x-api-key", api_key)
                    .header("anthropic-version", "2023-06-01")
                    .json(&json!({
                        "model": chosen_model,
                        "max_tokens": 2048,
                        "messages": [{ "role": "user", "content": prompt }]
                    }))
                    .send()
                    .await?
                    .json()
                    .await?;
                val.pointer("/content/0/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            }
            AiProtocol::Gemini => {
                let base_url = endpoint.replace("{model}", chosen_model);
                let sep = if base_url.contains('?') { '&' } else { '?' };
                let final_url = format!("{base_url}{sep}key={}", urlencoding::encode(api_key));
                let val: Value = self
                    .http
                    .post(&final_url)
                    .json(&json!({
                        "contents": [{ "parts": [{ "text": prompt }] }]
                    }))
                    .send()
                    .await?
                    .json()
                    .await?;
                val.pointer("/candidates/0/content/parts/0/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            }
        };

        let parsed = parse_json_array_from_llm(&content_text);
        Ok(LyricsAiResult {
            translated_lines: Some(align_line_count(lines.len(), parsed)),
            romanized_lines: None,
        })
    }
}

fn parse_json_array_from_llm(raw: &str) -> Vec<String> {
    let start = raw.find('[');
    let end = raw.rfind(']');
    if let (Some(s), Some(e)) = (start, end)
        && e > s
        && let Ok(arr) = serde_json::from_str::<Vec<String>>(&raw[s..=e])
    {
        return arr;
    }
    raw.lines().map(str::to_string).collect()
}

fn align_line_count(expected: usize, mut got: Vec<String>) -> Vec<String> {
    got.resize(expected, String::new());
    got
}
