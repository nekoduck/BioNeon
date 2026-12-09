//! 真实 Jev 端口：HTTP 调用 TypeSafe 的 System-1 判别模型。
//!
//! 把 [`JevRequest`] 翻成 TypeSafe 的请求体（state + 三类问题），回包再翻回 [`JevResponse`]：
//! - Noul → “是”的概率；
//! - Score → 取 `probabilities` 里概率最高的那一档（1 起数），比期望值更贴“档位”语义；
//! - Choice → 选中的选项名。
//!
//! 协议逻辑与 LLM 端口各写一份（两家 API 的请求 / 回包结构不一样），只共用 [`super::http`] 的客户端。

use std::time::Duration;

use serde_json::{Map, Value, json};

use super::http;
use crate::ports::{AiError, JevAnswer, JevJudge, JevQuestionKind, JevRequest, JevResponse, Usage};

/// TypeSafe 直连 API 端点。
pub const DEFAULT_BASE_URL: &str = "https://api.typesafe.ai/v1/systemone";
/// 模型路由：`jev-latest` 指向当前构建。
pub const DEFAULT_MODEL: &str = "jev-latest";
/// 读取 API key 的环境变量名。
pub const API_KEY_ENV: &str = "JEV_KEY";

const MAX_ATTEMPTS: u32 = 3;
const TIMEOUT: Duration = Duration::from_secs(30);

/// 照 TypeSafe System-1 作答的真实 Jev。
pub struct LiveJev {
    client: reqwest::blocking::Client,
    api_key: String,
    base_url: String,
    model: String,
}

impl LiveJev {
    /// 用给定 API key 装配（端点与模型取默认值）。
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            client: http::blocking_client(TIMEOUT),
            api_key: api_key.into(),
            base_url: DEFAULT_BASE_URL.to_owned(),
            model: DEFAULT_MODEL.to_owned(),
        }
    }

    /// 从环境变量 `JEV_KEY` 读 key 装配。
    pub fn from_env() -> Result<Self, AiError> {
        let key = std::env::var(API_KEY_ENV).map_err(|_| {
            AiError::Unavailable(format!("没有读到环境变量 {API_KEY_ENV}，无法调用真实 Jev"))
        })?;
        if key.trim().is_empty() {
            return Err(AiError::Unavailable(format!(
                "环境变量 {API_KEY_ENV} 是空的"
            )));
        }
        Ok(Self::new(key))
    }

    /// 自定义端点与模型（接别的 Jev 路由时用）。
    pub fn with_endpoint(mut self, base_url: impl Into<String>, model: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self.model = model.into();
        self
    }

    fn build_body(&self, request: &JevRequest) -> Value {
        let mut state = Map::new();
        for (key, value) in request.state.entries() {
            state.insert(key.clone(), Value::String(value.clone()));
        }
        let mut questions = Map::new();
        for question in &request.questions {
            let mut spec = Map::new();
            spec.insert("instructions".to_owned(), json!(question.question));
            match &question.kind {
                JevQuestionKind::Noul => {
                    spec.insert("type".to_owned(), json!("noul"));
                }
                JevQuestionKind::Score { levels } => {
                    spec.insert("type".to_owned(), json!("score"));
                    spec.insert("criteria".to_owned(), json!(levels));
                }
                JevQuestionKind::Choice { choices } => {
                    spec.insert("type".to_owned(), json!("choice"));
                    let criteria: Map<String, Value> = choices
                        .iter()
                        .map(|choice| (choice.name.clone(), json!(choice.description)))
                        .collect();
                    spec.insert("criteria".to_owned(), Value::Object(criteria));
                }
            }
            questions.insert(question.key.clone(), Value::Object(spec));
        }
        json!({
            "model": self.model,
            "state": Value::Object(state),
            "questions": Value::Object(questions),
        })
    }

    /// 发一次请求，返回解析后的 JSON（含重试）。
    fn post(&self, body: &Value) -> Result<Value, AiError> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            let response = self
                .client
                .post(&self.base_url)
                .header("Authorization", format!("Bearer {}", self.api_key))
                .header("Content-Type", "application/json")
                .json(body)
                .send();
            match response {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        return resp.json().map_err(|error| {
                            AiError::InvalidResponse(format!("Jev 回包不是合法 JSON：{error}"))
                        });
                    }
                    // 429 / 529 可重试；其余状态直接失败。
                    let retryable = status.as_u16() == 429 || status.as_u16() == 529;
                    if retryable && attempt < MAX_ATTEMPTS {
                        std::thread::sleep(backoff(attempt));
                        continue;
                    }
                    return Err(AiError::Unavailable(format!(
                        "Jev 返回 HTTP {}",
                        status.as_u16()
                    )));
                }
                Err(error) => {
                    if attempt < MAX_ATTEMPTS {
                        std::thread::sleep(backoff(attempt));
                        continue;
                    }
                    return Err(AiError::Unavailable(format!("Jev 请求失败：{error}")));
                }
            }
        }
    }
}

impl JevJudge for LiveJev {
    fn fan_out(&self, request: &JevRequest) -> Result<JevResponse, AiError> {
        self.fan_out_metered(request).0
    }

    fn fan_out_metered(
        &self,
        request: &JevRequest,
    ) -> (Result<JevResponse, AiError>, Option<Usage>) {
        match self.post(&self.build_body(request)) {
            Ok(json) => (read_answers(request, &json), usage(&json)),
            Err(error) => (Err(error), None),
        }
    }
}

/// 回包里的用量。TypeSafe 只报 token 数，不报价格，也查不到公开价目，所以成本记为未知。
fn usage(json: &Value) -> Option<Usage> {
    let usage = json.get("usage")?;
    let tokens = |field: &str| usage.get(field).and_then(Value::as_u64).unwrap_or(0);
    Some(Usage {
        model: json
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        input_tokens: tokens("input_tokens"),
        cached_input_tokens: 0,
        output_tokens: tokens("output_tokens"),
        cost_usd: None,
    })
}

/// 把回包里的回答按问题逐个翻成 [`JevResponse`]。
fn read_answers(request: &JevRequest, json: &Value) -> Result<JevResponse, AiError> {
    let answers = json
        .get("answers")
        .and_then(Value::as_object)
        .ok_or_else(|| AiError::InvalidResponse("Jev 回包缺少 answers".to_owned()))?;

    let mut response = JevResponse::new();
    for question in &request.questions {
        let raw = answers.get(&question.key).ok_or_else(|| {
            AiError::InvalidResponse(format!("Jev 没有回答问题 {}", question.key))
        })?;
        response = response.with(
            &question.key,
            parse_answer(&question.key, &question.kind, raw)?,
        );
    }
    Ok(response)
}

/// 把 TypeSafe 的一个回答翻成 [`JevAnswer`]。
fn parse_answer(key: &str, kind: &JevQuestionKind, raw: &Value) -> Result<JevAnswer, AiError> {
    match kind {
        JevQuestionKind::Noul => {
            let probability = raw.get("noul").and_then(Value::as_f64).ok_or_else(|| {
                AiError::InvalidResponse(format!("问题 {key} 的 noul 字段缺失或不是数字"))
            })?;
            Ok(JevAnswer::Noul { probability })
        }
        JevQuestionKind::Score { levels } => {
            // 取概率最高的一档；缺概率分布时退回按 score 期望值四舍五入。
            let level = argmax_level(raw)
                .or_else(|| {
                    raw.get("score")
                        .and_then(Value::as_f64)
                        .map(|score| score.round() as i64 + 1)
                })
                .ok_or_else(|| {
                    AiError::InvalidResponse(format!("问题 {key} 缺少 score / probabilities"))
                })?;
            let level = level.clamp(1, levels.len() as i64) as u8;
            Ok(JevAnswer::Score { level })
        }
        JevQuestionKind::Choice { .. } => {
            let choice = raw
                .get("choice")
                .and_then(Value::as_str)
                .ok_or_else(|| AiError::InvalidResponse(format!("问题 {key} 的 choice 字段缺失")))?
                .to_owned();
            Ok(JevAnswer::Choice { choice })
        }
    }
}

/// 从 `probabilities`（档位下标 → 概率，下标从 0 起）里取概率最大的档位，返回 1 起数的档位。
fn argmax_level(raw: &Value) -> Option<i64> {
    let probabilities = raw.get("probabilities")?.as_object()?;
    let mut best: Option<(i64, f64)> = None;
    for (index, probability) in probabilities {
        let index: i64 = index.parse().ok()?;
        let probability = probability.as_f64()?;
        if best.is_none_or(|(_, top)| probability > top) {
            best = Some((index, probability));
        }
    }
    best.map(|(index, _)| index + 1)
}

/// 指数退避：第 n 次重试前等 n × 400 毫秒。
fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(400 * u64::from(attempt))
}
