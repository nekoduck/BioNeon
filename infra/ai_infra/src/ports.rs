//! AI 端口：Jev（System-1 判断）与 LLM（System-2 生成）的调用接口。
//!
//! 各模块的流水线只认这两个 trait：
//! - 硬编码阶段接模块自己的剧本实现（`scripted`）；
//! - 接入真实 AI 时换成 [`crate::live`] 的 HTTP 客户端，流水线、阈值和钳制代码不动。
//!
//! LLM 请求对任务泛型：任务枚举由各模块自己定义，并通过 [`LlmTask`] 说明真实客户端该怎么跑它。

use std::fmt;

/// 喂给 AI 的精简英文状态切片：有序的“键 → 英文短文本”。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AiState {
    entries: Vec<(String, String)>,
}

impl AiState {
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加一项（链式调用）。
    pub fn with(mut self, key: &str, value: impl Into<String>) -> Self {
        self.entries.push((key.to_owned(), value.into()));
        self
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    /// 把某一项读成数字；没有这一项或它不是数字时为 `None`。
    pub fn number(&self, key: &str) -> Option<f64> {
        self.get(key)?.trim().parse().ok()
    }

    pub fn entries(&self) -> &[(String, String)] {
        &self.entries
    }
}

/// Jev 的一个 Choice 选项：名字 + 给判别模型看的英文释义。
///
/// 真实 Jev 的 Choice 题要求每个选项带一句释义（`criteria`），判别才准；
/// 剧本 Jev 只认名字，忽略释义。
#[derive(Debug, Clone, PartialEq)]
pub struct ChoiceOption {
    pub name: String,
    pub description: String,
}

/// Jev 的三种判断原语。
#[derive(Debug, Clone, PartialEq)]
pub enum JevQuestionKind {
    /// 是 / 否判断：返回“是”的校准概率。
    Noul,
    /// 分档打分：返回选中的档位。`levels` 是每一档的英文释义，从第 1 档到第 N 档。
    Score { levels: Vec<String> },
    /// 多选一：返回选中的选项。
    Choice { choices: Vec<ChoiceOption> },
}

/// Fan-Out 里的一个问题。
#[derive(Debug, Clone, PartialEq)]
pub struct JevQuestion {
    pub key: String,
    pub question: String,
    pub kind: JevQuestionKind,
}

impl JevQuestion {
    pub fn noul(key: &str, question: &str) -> Self {
        Self {
            key: key.to_owned(),
            question: question.to_owned(),
            kind: JevQuestionKind::Noul,
        }
    }

    /// 档位为 `"1"..="max_level"` 的打分题（档位只有编号，没有释义）。
    pub fn score(key: &str, question: &str, max_level: u8) -> Self {
        Self {
            key: key.to_owned(),
            question: question.to_owned(),
            kind: JevQuestionKind::Score {
                levels: (1..=max_level).map(|level| level.to_string()).collect(),
            },
        }
    }

    /// 每一档都带英文释义的打分题；档位数等于 `levels.len()`。
    pub fn score_described(key: &str, question: &str, levels: &[&str]) -> Self {
        Self {
            key: key.to_owned(),
            question: question.to_owned(),
            kind: JevQuestionKind::Score {
                levels: levels.iter().map(|level| (*level).to_owned()).collect(),
            },
        }
    }

    /// 选项只有名字、没有释义的多选一题（名字同时当释义）。
    pub fn choice(key: &str, question: &str, choices: &[&str]) -> Self {
        Self::choice_described(
            key,
            question,
            &choices
                .iter()
                .map(|name| (*name, *name))
                .collect::<Vec<_>>(),
        )
    }

    /// 每个选项都带英文释义的多选一题。
    pub fn choice_described(key: &str, question: &str, choices: &[(&str, &str)]) -> Self {
        Self {
            key: key.to_owned(),
            question: question.to_owned(),
            kind: JevQuestionKind::Choice {
                choices: choices
                    .iter()
                    .map(|(name, description)| ChoiceOption {
                        name: (*name).to_owned(),
                        description: (*description).to_owned(),
                    })
                    .collect(),
            },
        }
    }
}

/// 一次 Fan-Out：同一份 state 上并行评估的全部问题，对应 1 次 Jev API 调用。
#[derive(Debug, Clone, PartialEq)]
pub struct JevRequest {
    pub state: AiState,
    pub questions: Vec<JevQuestion>,
}

/// Jev 对一个问题的回答。
#[derive(Debug, Clone, PartialEq)]
pub enum JevAnswer {
    Noul {
        probability: f64,
    },
    /// 选中的档位，从 1 开始数。
    Score {
        level: u8,
    },
    Choice {
        choice: String,
    },
}

/// 一次 Fan-Out 的全部回答，按问题的键读取。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JevResponse {
    answers: Vec<(String, JevAnswer)>,
}

impl JevResponse {
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加一个回答（链式调用）。
    pub fn with(mut self, key: &str, answer: JevAnswer) -> Self {
        self.answers.push((key.to_owned(), answer));
        self
    }

    pub fn answers(&self) -> &[(String, JevAnswer)] {
        &self.answers
    }

    fn answer(&self, key: &str) -> Result<&JevAnswer, AiError> {
        self.answers
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, answer)| answer)
            .ok_or_else(|| AiError::InvalidResponse(format!("Jev 没有回答问题 {key}")))
    }

    /// 读一个 Noul 概率；不在 0~1 之间算无效回答。
    pub fn noul(&self, key: &str) -> Result<f64, AiError> {
        match self.answer(key)? {
            JevAnswer::Noul { probability } if (0.0..=1.0).contains(probability) => {
                Ok(*probability)
            }
            other => Err(AiError::InvalidResponse(format!(
                "问题 {key} 应返回 0~1 的 Noul 概率，实际是 {other:?}"
            ))),
        }
    }

    /// 读一个 Score 档位；不在 `1..=max_level` 之间算无效回答。
    pub fn score(&self, key: &str, max_level: u8) -> Result<u8, AiError> {
        match self.answer(key)? {
            JevAnswer::Score { level } if (1..=max_level).contains(level) => Ok(*level),
            other => Err(AiError::InvalidResponse(format!(
                "问题 {key} 应返回 1~{max_level} 的 Score 档位，实际是 {other:?}"
            ))),
        }
    }

    /// 读一个 Choice 选项。
    pub fn choice(&self, key: &str) -> Result<&str, AiError> {
        match self.answer(key)? {
            JevAnswer::Choice { choice } => Ok(choice),
            other => Err(AiError::InvalidResponse(format!(
                "问题 {key} 应返回 Choice 选项，实际是 {other:?}"
            ))),
        }
    }
}

/// 真实 LLM 用哪一档模型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModelTier {
    /// 快而便宜（Claude Haiku）：改写、摘要、短文案。
    Light,
    /// 更强的创意与一致性（Claude Sonnet）：发明、长台词、多角色剧场。
    Strong,
}

/// 推理强度（Claude 的 `output_config.effort`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Effort {
    Low,
    Medium,
    High,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// 真实 LLM 跑一个任务的配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LlmProfile {
    pub tier: ModelTier,
    pub effort: Effort,
    /// 主模型（Claude）的输出预算。中文每字折算 token 更多，要留足，免得 JSON 被截断成残包。
    pub max_tokens: u32,
    /// 兜底模型（DeepSeek）的输出预算：它会先推理再作答，推理也吃预算，所以比主模型宽。
    pub fallback_max_tokens: u32,
    /// 主模型的输出写到 `max_tokens` 被截断时怎么办。
    pub on_truncation: OnTruncation,
}

/// 主模型（Claude）的输出写到预算上限被截断时怎么办。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OnTruncation {
    /// 当作失败：残缺的 JSON 不能用。
    Fail,
    /// 把已经写出来的部分补全成合法 JSON 交出去。给“各段互不依赖、调用方能把写失控的那一段裁掉”
    /// 的任务用：前面写完的段落照常用，不白扔这次调用。
    KeepWritten,
}

/// 一个模块的 LLM 任务。每个模块定义自己的任务枚举并实现它；真实客户端只通过这里知道任务。
pub trait LlmTask: Copy + fmt::Debug + PartialEq + Send + Sync + 'static {
    /// 任务名（英文 snake_case），写进调用记录。
    fn name(self) -> &'static str;
    /// 真实 LLM 怎么跑这个任务。
    fn profile(self) -> LlmProfile;
    /// 结构化输出的 JSON Schema（Claude 的 `output_config.format`）。
    fn output_schema(self) -> serde_json::Value;
}

/// 一次 LLM 生成请求。
#[derive(Debug, Clone, PartialEq)]
pub struct LlmRequest<T: LlmTask> {
    pub task: T,
    /// 任务指令（系统提示词），含输出 JSON 的字段约定。
    pub instruction: String,
    pub state: AiState,
}

/// AI 调用失败。流水线拿到它之后在模块内部降级，不向接口外抛错。
#[derive(Debug, Clone, PartialEq)]
pub enum AiError {
    /// 服务给不出回答：网络失败、超时，或硬编码剧本库没有收录。
    Unavailable(String),
    /// 有回答，但结构不符合约定。
    InvalidResponse(String),
    /// 被内容安全分类器拒答。单独成一类：换一个模型重试才有意义，网络失败重试别的模型也没用
    /// （见 [`crate::live::FallbackLlm`]）。
    Refused(String),
}

impl AiError {
    /// 是不是内容拒答（而非网络 / 结构问题）。
    pub fn is_refusal(&self) -> bool {
        matches!(self, Self::Refused(_))
    }
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(reason) => write!(f, "AI 不可用：{reason}"),
            Self::InvalidResponse(reason) => write!(f, "AI 输出不符合约定：{reason}"),
            Self::Refused(reason) => write!(f, "AI 拒答：{reason}"),
        }
    }
}

impl std::error::Error for AiError {}

/// 一次 AI 调用的用量：服务方回包里报的模型与 token 数；知道这家价目时附上折算的美元成本。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Usage {
    /// 服务方回包里报的模型名（Claude 的模型名，或 Jev 的版本号）。
    pub model: String,
    /// 输入 token 总数，含从提示词缓存读出的部分。
    pub input_tokens: u64,
    /// 其中从提示词缓存读出的输入 token（按缓存价计费）。
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    /// 按价目表折算的美元成本。不知道这家价目时为 `None`，只记 token。
    pub cost_usd: Option<f64>,
}

impl Usage {
    /// 两次调用的用量相加（兜底重试用）。模型名取后一次的；有一边成本未知，总成本就未知。
    pub fn sum(first: Option<Usage>, second: Option<Usage>) -> Option<Usage> {
        match (first, second) {
            (Some(first), Some(second)) => Some(Usage {
                model: second.model,
                input_tokens: first.input_tokens + second.input_tokens,
                cached_input_tokens: first.cached_input_tokens + second.cached_input_tokens,
                output_tokens: first.output_tokens + second.output_tokens,
                cost_usd: first.cost_usd.zip(second.cost_usd).map(|(a, b)| a + b),
            }),
            (first, None) => first,
            (None, second) => second,
        }
    }
}

/// Jev：非自回归判别式模型，只判断、不生成文本、不做数学。
pub trait JevJudge: Send + Sync {
    /// 单次 Fan-Out：一次调用并行回答 `request.questions` 里的全部问题。
    fn fan_out(&self, request: &JevRequest) -> Result<JevResponse, AiError>;

    /// 同 [`JevJudge::fan_out`]，并带回这次调用的用量（失败的调用只要服务方回了包，也有用量）。
    /// 默认实现不知道用量（剧本后端就是这样），真实客户端覆盖它。
    fn fan_out_metered(
        &self,
        request: &JevRequest,
    ) -> (Result<JevResponse, AiError>, Option<Usage>) {
        (self.fan_out(request), None)
    }
}

/// LLM：只在流水线需要创造内容时按需调用。
pub trait LlmGenerator<T: LlmTask>: Send + Sync {
    /// 按任务生成结构化输出，返回 JSON 文本。
    fn generate(&self, request: &LlmRequest<T>) -> Result<String, AiError>;

    /// 同 [`LlmGenerator::generate`]，并带回这次调用的用量（拒答、截断的调用也计费，也有用量）。
    /// 默认实现不知道用量（剧本后端就是这样），真实客户端覆盖它。
    fn generate_metered(
        &self,
        request: &LlmRequest<T>,
    ) -> (Result<String, AiError>, Option<Usage>) {
        (self.generate(request), None)
    }
}
