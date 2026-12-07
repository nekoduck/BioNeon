//! 真实 LLM 端口：HTTP 调用 Claude Messages API，用结构化输出（`output_config.format`）
//! 保证回包就是符合 `drafts` 约定的 JSON。
//!
//! 因地制宜选模型：
//! - 摘要（`summarize_idea`）：Haiku，关掉思考、低 effort —— 只是把中文改写成一句英文，要快；
//! - 设计补丁（`design_patch`）：Haiku，关掉思考、中 effort —— 兼顾质量与延迟；
//! - 发明突变（`invent_mutation`）：Sonnet，关掉思考、中 effort —— 更强的创意与一致性，且不在
//!   基因合成的延迟关键路径上。
//!
//! 阶段二按方案“各写一份”，这份 HTTP 处理只服务 LLM，不与 Jev 端口共用。

use std::time::Duration;

use serde_json::{Map, Value, json};

use super::http;
use super::schema;
use crate::ports::{AiError, LlmGenerator, LlmRequest, LlmTask};

/// Claude Messages API 端点（官方主机，绝不走 `ANTHROPIC_BASE_URL`，那是 Claude Code 自己的）。
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com/v1/messages";
/// API 版本头。
pub const API_VERSION: &str = "2026-10-21";
/// 读取 API key 的环境变量名。
pub const API_KEY_ENV: &str = "CLAUDE_KEY";

const HAIKU: &str = "claude-haiku-5-5";
const SONNET: &str = "claude-sonnet-5-5";
const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_ATTEMPTS: u32 = 3;

/// 照 Claude Messages API 作答的真实 LLM。
pub struct LiveLlm {
    client: reqwest::blocking::Client,
    api_key: String,
    base_url: String,
}

/// 一个任务用哪个模型、关不关思考、多大 effort、留多少输出预算。
struct TaskProfile {
    model: &'static str,
    /// 关掉思考用哪种方式：Haiku 用 `disabled`，Sonnet 用 `between_tools`。
    thinking_off: &'static str,
    effort: &'static str,
    max_tokens: u32,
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

    fn profile(task: LlmTask) -> TaskProfile {
        match task {
            LlmTask::SummarizeIdea => TaskProfile {
                model: HAIKU,
                thinking_off: "disabled",
                effort: "low",
                max_tokens: 800,
            },
            // 中文输出每字折算 token 更多，预算留足，免得长补丁把 JSON 截断成残包。
            LlmTask::DesignPatch => TaskProfile {
                model: HAIKU,
                thinking_off: "disabled",
                effort: "medium",
                max_tokens: 4000,
            },
            LlmTask::InventMutation => TaskProfile {
                model: SONNET,
                thinking_off: "between_tools",
                effort: "medium",
                max_tokens: 6000,
            },
        }
    }

    fn build_body(&self, request: &LlmRequest, profile: &TaskProfile) -> Value {
        // state 作为 JSON 对象拼进系统提示词，和硬编码阶段喂给剧本 LLM 的信息一致。
        let mut state = Map::new();
        for (key, value) in request.state.entries() {
            state.insert(key.clone(), Value::String(value.clone()));
        }
        let system = format!(
            "{}\n\nState (JSON):\n{}",
            request.instruction,
            Value::Object(state)
        );
        json!({
            "model": profile.model,
            "max_tokens": profile.max_tokens,
            "thinking": { "type": profile.thinking_off },
            "output_config": {
                "effort": profile.effort,
                "format": { "type": "json_schema", "schema": schema::for_task(request.task) },
            },
            "system": system,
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

impl LlmGenerator for LiveLlm {
    fn generate(&self, request: &LlmRequest) -> Result<String, AiError> {
        let profile = Self::profile(request.task);
        let body = self.build_body(request, &profile);
        let json = self.post(&body)?;

        // 安全分类器可能拒答：stop_reason == "refusal"。单独报成 `Refused`，让上层的兜底
        // 生成器据此换模型重试（见 `super::FallbackLlm`）。
        if json.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
            return Err(AiError::Refused(
                "Claude 安全分类器拒答了这次请求".to_owned(),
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

/// 指数退避：第 n 次重试前等 n × 500 毫秒。
fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(500 * u64::from(attempt))
}
