//! 兜底 LLM 端口：HTTP 调用 DeepSeek 的 Chat Completions API（OpenAI 兼容）。
//!
//! 只在主模型（Claude）被安全分类器拒答时，由 [`super::FallbackLlm`] 调用。DeepSeek 的拒答口径
//! 和 Claude 不同，有些被 Claude 拦下的生成请求它会照常完成，正好用来兜底。
//!
//! 和 `llm.rs`（Claude）各写一份协议逻辑：两家 API 的请求 / 回包结构不一样。
//! 共用的只有 `http` 里那个与业务无关的 HTTP 客户端（代理 + 根证书），以及系统提示词的拼法。
//!
//! DeepSeek 的 V4 系列是会先“想”再答的推理模型：思考会吃掉 `max_tokens` 预算，所以这里统一用
//! 低 `reasoning_effort`，并把预算留足，免得推理把正文挤没了。输出用 JSON 模式
//! （`response_format = json_object`）保证回包是合法 JSON，字段约定仍由 state 里的指令给出
//! （和喂 Claude 的是同一份指令），再交给 `drafts` 解析与语义自检。

use std::time::Duration;

use serde_json::{Value, json};

use super::http;
use super::llm::system_prompt;
use crate::ports::{AiError, LlmGenerator, LlmRequest, LlmTask, Usage};

/// DeepSeek Chat Completions 端点（官方主机）。
pub const DEFAULT_BASE_URL: &str = "https://api.deepseek.com/chat/completions";
/// 读取 API key 的环境变量名。
pub const API_KEY_ENV: &str = "DPSK_KEY";
/// 选模型的环境变量名；没设就用 [`DEFAULT_MODEL`]。
pub const MODEL_ENV: &str = "DPSK_MODEL";
/// 默认模型：DeepSeek-V4-Pro，兜底看重产出质量而非速度（拒答很少见，不在延迟关键路径）。
pub const DEFAULT_MODEL: &str = "deepseek-v4-pro";
/// 推理强度：这些生成任务不需要深推理，用低档省掉大部分思考 token。
const REASONING_EFFORT: &str = "low";

const TIMEOUT: Duration = Duration::from_secs(90);
const MAX_ATTEMPTS: u32 = 3;

/// 照 DeepSeek Chat Completions API 作答的兜底 LLM。
pub struct LiveDeepSeek {
    client: reqwest::blocking::Client,
    api_key: String,
    model: String,
    base_url: String,
}

impl LiveDeepSeek {
    /// 用给定 API key 装配（端点、模型取默认值）。
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            client: http::blocking_client(TIMEOUT),
            api_key: api_key.into(),
            model: DEFAULT_MODEL.to_owned(),
            base_url: DEFAULT_BASE_URL.to_owned(),
        }
    }

    /// 从环境变量 `DPSK_KEY` 读 key 装配；模型可用 `DPSK_MODEL` 覆盖。没配 key 即 `Unavailable`。
    pub fn from_env() -> Result<Self, AiError> {
        let key = std::env::var(API_KEY_ENV).map_err(|_| {
            AiError::Unavailable(format!("没有读到环境变量 {API_KEY_ENV}，没有兜底 LLM"))
        })?;
        if key.trim().is_empty() {
            return Err(AiError::Unavailable(format!(
                "环境变量 {API_KEY_ENV} 是空的"
            )));
        }
        let mut deepseek = Self::new(key);
        if let Ok(model) = std::env::var(MODEL_ENV) {
            if !model.trim().is_empty() {
                deepseek.model = model.trim().to_owned();
            }
        }
        Ok(deepseek)
    }

    /// 自定义端点（接别的兼容端点时用）。
    pub fn with_endpoint(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    fn build_body<T: LlmTask>(&self, request: &LlmRequest<T>) -> Value {
        // system 消息 = 指令 + state（和喂 Claude 的拼法一致），保证两家看到同一份约定。
        json!({
            "model": self.model,
            "max_tokens": request.task.profile().fallback_max_tokens,
            "reasoning_effort": REASONING_EFFORT,
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": system_prompt(request) },
                { "role": "user", "content": "Produce the JSON now." },
            ],
        })
    }

    fn post(&self, body: &Value) -> Result<Value, AiError> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            let response = self
                .client
                .post(&self.base_url)
                .header("authorization", format!("Bearer {}", self.api_key))
                .header("content-type", "application/json")
                .json(body)
                .send();
            match response {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        return resp.json().map_err(|error| {
                            AiError::InvalidResponse(format!("兜底 LLM 回包不是合法 JSON：{error}"))
                        });
                    }
                    let code = status.as_u16();
                    let retryable = code == 429 || code == 503;
                    if retryable && attempt < MAX_ATTEMPTS {
                        std::thread::sleep(backoff(attempt));
                        continue;
                    }
                    return Err(AiError::Unavailable(format!("兜底 LLM 返回 HTTP {code}")));
                }
                Err(error) => {
                    if attempt < MAX_ATTEMPTS {
                        std::thread::sleep(backoff(attempt));
                        continue;
                    }
                    return Err(AiError::Unavailable(format!("兜底 LLM 请求失败：{error}")));
                }
            }
        }
    }
}

impl<T: LlmTask> LlmGenerator<T> for LiveDeepSeek {
    fn generate(&self, request: &LlmRequest<T>) -> Result<String, AiError> {
        self.generate_metered(request).0
    }

    fn generate_metered(
        &self,
        request: &LlmRequest<T>,
    ) -> (Result<String, AiError>, Option<Usage>) {
        match self.post(&self.build_body(request)) {
            Ok(json) => (read_reply(&json), usage(&json)),
            Err(error) => (Err(error), None),
        }
    }
}

/// 回包里的用量（OpenAI 兼容格式）。没有可靠的价目来源，成本记为未知。
fn usage(json: &Value) -> Option<Usage> {
    let usage = json.get("usage")?;
    let tokens = |field: &str| usage.get(field).and_then(Value::as_u64).unwrap_or(0);
    Some(Usage {
        model: json
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        input_tokens: tokens("prompt_tokens"),
        cached_input_tokens: tokens("prompt_cache_hit_tokens"),
        output_tokens: tokens("completion_tokens"),
        cost_usd: None,
    })
}

/// 从回包里取出 JSON 正文，或者说明为什么取不出来。
fn read_reply(json: &Value) -> Result<String, AiError> {
    let choice = json
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .ok_or_else(|| AiError::InvalidResponse("兜底 LLM 回包里没有 choices".to_owned()))?;
    // 被预算截断（推理吃太多）时正文可能是半截 JSON，照常交给 drafts 解析去判不合约定。
    let text = choice
        .get("message")
        .and_then(|message| message.get("content"))
        .and_then(Value::as_str)
        .ok_or_else(|| AiError::InvalidResponse("兜底 LLM 回包里没有正文".to_owned()))?;
    if text.trim().is_empty() {
        let reason = choice
            .get("finish_reason")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        return Err(AiError::InvalidResponse(format!(
            "兜底 LLM 返回空正文（finish_reason={reason}）"
        )));
    }
    Ok(text.to_owned())
}

/// 指数退避：第 n 次重试前等 n × 500 毫秒。
fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(500 * u64::from(attempt))
}
