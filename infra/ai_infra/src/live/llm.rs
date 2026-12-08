//! 真实 LLM 端口：HTTP 调用 Claude Messages API，用结构化输出（`output_config.format`）
//! 保证回包就是符合任务 JSON Schema 的 JSON。
//!
//! 系统提示词分两块：任务指令在前、打上提示词缓存标记，每回合变化的 state 在后。同一个任务的指令
//! 每次都一样，第二次起就从缓存里读，只按缓存价计费。
//!
//! 每个任务跑哪档模型、多大 effort、留多少输出预算，由任务自己的 [`LlmTask::profile`] 决定：
//! - [`ModelTier::Light`] → Haiku，关掉思考（`disabled`）；
//! - [`ModelTier::Strong`] → Sonnet，关掉思考（Sonnet 用 `between_tools`）。
//!
//! 回包写到 `max_tokens` 上限被截断时，按任务的 [`OnTruncation`] 办：要么算失败，要么把已经写出来的
//! 部分补全成合法 JSON 再交出去（见 [`close_truncated_json`]），能不能用由调用方的草稿解析和自检决定。
//!
//! 协议逻辑与 Jev 端口各写一份，只共用 [`super::http`] 的客户端。

use std::time::Duration;

use serde_json::{Map, Value, json};

use super::http;
use crate::ports::{AiError, LlmGenerator, LlmRequest, LlmTask, ModelTier, OnTruncation, Usage};

/// Claude Messages API 端点（官方主机，绝不走 `ANTHROPIC_BASE_URL`，那是 Claude Code 自己的）。
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com/v1/messages";
/// API 版本头。
pub const API_VERSION: &str = "2026-10-21";
/// 读取 API key 的环境变量名。
pub const API_KEY_ENV: &str = "CLAUDE_KEY";

const HAIKU: &str = "claude-haiku-5-5";
const SONNET: &str = "claude-sonnet-5-5";

/// 每百万 token 的美元价目（输入，输出，缓存读）：Anthropic 官方一方 API 价目，2026 年 11 月。
/// 写缓存（5 分钟有效期）按输入价的 1.25 倍。Haiku 的价目只对 10 万 token 以内的提示词成立，
/// 这里的提示词只有几千 token。
const PRICES_PER_MTOK: [(&str, f64, f64, f64); 2] =
    [(HAIKU, 0.10, 0.50, 0.01), (SONNET, 2.0, 10.0, 0.10)];
const CACHE_WRITE_MULTIPLIER: f64 = 1.25;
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
            "system": [
                {
                    "type": "text",
                    "text": request.instruction,
                    "cache_control": { "type": "ephemeral" },
                },
                { "type": "text", "text": state_block(request) },
            ],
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
        self.generate_metered(request).0
    }

    fn generate_metered(
        &self,
        request: &LlmRequest<T>,
    ) -> (Result<String, AiError>, Option<Usage>) {
        match self.post(&self.build_body(request)) {
            Ok(reply) => (read_reply(request, &reply), usage(&reply)),
            Err(error) => (Err(error), None),
        }
    }
}

/// 回包里的用量。`input_tokens` 只是没走缓存的那部分，写缓存、读缓存的 token 另报。
fn usage(reply: &Value) -> Option<Usage> {
    let usage = reply.get("usage")?;
    let tokens = |field: &str| usage.get(field).and_then(Value::as_u64).unwrap_or(0);
    let model = reply
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let uncached = tokens("input_tokens");
    let written = tokens("cache_creation_input_tokens");
    let read = tokens("cache_read_input_tokens");
    let output_tokens = tokens("output_tokens");
    let cost_usd = PRICES_PER_MTOK
        .iter()
        .find(|(name, ..)| model.starts_with(name))
        .map(|(_, input_price, output_price, read_price)| {
            (uncached as f64 * input_price
                + written as f64 * input_price * CACHE_WRITE_MULTIPLIER
                + read as f64 * read_price
                + output_tokens as f64 * output_price)
                / 1e6
        });
    Some(Usage {
        model,
        input_tokens: uncached + written + read,
        cached_input_tokens: read,
        output_tokens,
        cost_usd,
    })
}

/// 从回包里取出 JSON 文本，或者说明为什么取不出来。
fn read_reply<T: LlmTask>(request: &LlmRequest<T>, reply: &Value) -> Result<String, AiError> {
    let stop_reason = reply.get("stop_reason").and_then(Value::as_str);

    // 安全分类器可能拒答：stop_reason == "refusal"。单独报成 `Refused`，让上层的兜底
    // 生成器据此换模型重试（见 `super::FallbackLlm`）。
    if stop_reason == Some("refusal") {
        return Err(AiError::Refused(
            "Claude 安全分类器拒答了这次请求".to_owned(),
        ));
    }
    // output_config.format 保证第一个文本块就是符合 schema 的 JSON 文本。
    let text = reply
        .get("content")
        .and_then(Value::as_array)
        .and_then(|blocks| {
            blocks
                .iter()
                .find(|block| block.get("type").and_then(Value::as_str) == Some("text"))
        })
        .and_then(|block| block.get("text"))
        .and_then(Value::as_str);
    // 写到 max_tokens 被截断的 JSON 解析不了：单独报出来，免得被当成“格式不对”。
    let truncated = || AiError::InvalidResponse("LLM 输出写到 max_tokens 上限被截断".to_owned());
    match (text, stop_reason) {
        // 被截断多半是模型在最后一个字符串里收不住，一句接一句地写到写满，前面的字段都是完整的。
        // 任务说了能用，就把写了一半的 JSON 补全交出去，不白扔这次调用。
        (Some(text), Some("max_tokens")) => match request.task.profile().on_truncation {
            OnTruncation::KeepWritten => Ok(close_truncated_json(text)),
            OnTruncation::Fail => Err(truncated()),
        },
        (Some(text), _) => Ok(text.to_owned()),
        (None, Some("max_tokens")) => Err(truncated()),
        (None, _) => Err(AiError::InvalidResponse("LLM 回包里没有文本块".to_owned())),
    }
}

/// 把写到一半被截断的 JSON 文本补全：收住没写完的字符串，再按嵌套顺序补上右括号。
///
/// 只管“截在某个字符串中间”这一种（实际遇到的就是这种）。截在别处（键名之后、逗号之后、
/// 转义序列中间）补出来的仍然不是合法 JSON，调用方解析失败，照旧按没有产出处理。
fn close_truncated_json(partial: &str) -> String {
    let mut closers = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    for c in partial.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '{' => closers.push('}'),
            '[' => closers.push(']'),
            '}' | ']' => {
                closers.pop();
            }
            _ => {}
        }
    }
    let mut closed = partial.to_owned();
    if in_string {
        // 截在反斜杠后面：那个没写完的转义符不要了。
        if escaped {
            closed.pop();
        }
        closed.push('"');
    }
    while let Some(closer) = closers.pop() {
        closed.push(closer);
    }
    closed
}

/// 系统提示词 = 任务指令 + state（JSON 对象）。两家 LLM（主、兜底）看到的是同样的内容；
/// Claude 这边分成两块发，好让指令走提示词缓存。
pub(crate) fn system_prompt<T: LlmTask>(request: &LlmRequest<T>) -> String {
    format!("{}\n\n{}", request.instruction, state_block(request))
}

/// 系统提示词里 state 那一块。
fn state_block<T: LlmTask>(request: &LlmRequest<T>) -> String {
    let mut state = Map::new();
    for (key, value) in request.state.entries() {
        state.insert(key.clone(), Value::String(value.clone()));
    }
    format!("State (JSON):\n{}", Value::Object(state))
}

/// 指数退避：第 n 次重试前等 n × 500 毫秒。
fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(500 * u64::from(attempt))
}
