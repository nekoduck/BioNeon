//! 真实 LLM 端口：HTTP 调用 Claude Messages API，用结构化输出（`output_config.format`）
//! 保证回包就是符合任务 JSON Schema 的 JSON。
//!
//! 每个任务跑哪档模型、多大 effort、留多少输出预算，由任务自己的 [`LlmTask::profile`] 决定：
//! - [`ModelTier::Light`] → Haiku，关掉思考（`disabled`）；
//! - [`ModelTier::Strong`] → Sonnet，关掉思考（Sonnet 用 `between_tools`）。
//!
//! 协议逻辑与 Jev 端口各写一份，只共用 [`super::http`] 的客户端。

use std::time::Duration;

use serde_json::{Map, Value, json};

use super::http;
use crate::ports::{AiError, LlmGenerator, LlmRequest, LlmTask, ModelTier};

/// Claude Messages API 端点（官方主机，绝不走 `ANTHROPIC_BASE_URL`，那是 Claude Code 自己的）。
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com/v1/messages";
/// API 版本头。
pub const API_VERSION: &str = "2026-10-21";
/// 读取 API key 的环境变量名。
pub const API_KEY_ENV: &str = "CLAUDE_KEY";

const HAIKU: &str = "claude-haiku-5-5";
const SONNET: &str = "claude-sonnet-5-5";
const TIMEOUT: Duration = Duration::from_secs(90);
const MAX_ATTEMPTS: u32 = 3;

/// 照 Claude Messages API 作答的真实 LLM。对任意模块的任务枚举都适用。
pub struct LiveLlm {
    client: reqwest::blocking::Client,
    api_key: String,
    base_url: String,
}

impl LiveLlm {
    /// 用给定 API key 装配（端点取官方默认值）。
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            client: http::blocking_client(TIMEOUT),
            api_key: api_key.into(),
            base_url: DEFAULT_BASE_URL.to_owned(),
        }
    }

    /// 从环境变量 `CLAUDE_KEY` 读 key 装配。
    pub fn from_env() -> Result<Self, AiError> {
        let key = std::env::var(API_KEY_ENV).map_err(|_| {
            AiError::Unavailable(format!("没有读到环境变量 {API_KEY_ENV}，无法调用真实 LLM"))
        })?;
        if key.trim().is_empty() {
            return Err(AiError::Unavailable(format!(
                "环境变量 {API_KEY_ENV} 是空的"
            )));
        }
        Ok(Self::new(key))
    }

    /// 自定义端点（接别的兼容端点时用）。
    pub fn with_endpoint(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    fn build_body<T: LlmTask>(&self, request: &LlmRequest<T>) -> Value {
        let profile = request.task.profile();
        let (model, thinking_off) = match profile.tier {
            ModelTier::Light => (HAIKU, "disabled"),
            ModelTier::Strong => (SONNET, "between_tools"),
        };
        json!({
            "model": model,
            "max_tokens": profile.max_tokens,
            "thinking": { "type": thinking_off },
            "output_config": {
                "effort": profile.effort.as_str(),
                "format": { "type": "json_schema", "schema": request.task.output_schema() },
            },
            "system": system_prompt(request),
            "messages": [{ "role": "user", "content": "Produce the JSON now." }],
        })
    }

    fn post(&self, body: &Value) -> Result<Value, AiError> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            let response = self
                .client
                .post(&self.base_url)
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", API_VERSION)
                .header("content-type", "application/json")
                .json(body)
                .send();
            match response {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        return resp.json().map_err(|error| {
                            AiError::InvalidResponse(format!("LLM 回包不是合法 JSON：{error}"))
                        });
                    }
                    let retryable = status.as_u16() == 429 || status.as_u16() == 529;
                    if retryable && attempt < MAX_ATTEMPTS {
                        std::thread::sleep(backoff(attempt));
                        continue;
                    }
                    return Err(AiError::Unavailable(format!(
                        "LLM 返回 HTTP {}",
                        status.as_u16()
                    )));
                }
                Err(error) => {
                    if attempt < MAX_ATTEMPTS {
                        std::thread::sleep(backoff(attempt));
                        continue;
                    }
                    return Err(AiError::Unavailable(format!("LLM 请求失败：{error}")));
                }
            }
        }
    }
}

impl<T: LlmTask> LlmGenerator<T> for LiveLlm {
    fn generate(&self, request: &LlmRequest<T>) -> Result<String, AiError> {
        let json = self.post(&self.build_body(request))?;

        // 安全分类器可能拒答：stop_reason == "refusal"。单独报成 `Refused`，让上层的兜底
        // 生成器据此换模型重试（见 `super::FallbackLlm`）。
        if json.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
            return Err(AiError::Refused(
                "Claude 安全分类器拒答了这次请求".to_owned(),
            ));
        }
        // 写到 max_tokens 被截断的 JSON 解析不了：单独报出来，免得被当成“格式不对”。
        if json.get("stop_reason").and_then(Value::as_str) == Some("max_tokens") {
            return Err(AiError::InvalidResponse(
                "LLM 输出写到 max_tokens 上限被截断".to_owned(),
            ));
        }
        // output_config.format 保证第一个文本块就是符合 schema 的 JSON 文本。
        let text = json
            .get("content")
            .and_then(Value::as_array)
            .and_then(|blocks| {
                blocks
                    .iter()
                    .find(|block| block.get("type").and_then(Value::as_str) == Some("text"))
            })
            .and_then(|block| block.get("text"))
            .and_then(Value::as_str)
            .ok_or_else(|| AiError::InvalidResponse("LLM 回包里没有文本块".to_owned()))?;
        Ok(text.to_owned())
    }
}

/// 系统提示词 = 任务指令 + state（JSON 对象）。两家 LLM（主、兜底）看到的是同一份。
pub(crate) fn system_prompt<T: LlmTask>(request: &LlmRequest<T>) -> String {
    let mut state = Map::new();
    for (key, value) in request.state.entries() {
        state.insert(key.clone(), Value::String(value.clone()));
    }
    format!(
        "{}\n\nState (JSON):\n{}",
        request.instruction,
        Value::Object(state)
    )
}

/// 指数退避：第 n 次重试前等 n × 500 毫秒。
fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(500 * u64::from(attempt))
}
