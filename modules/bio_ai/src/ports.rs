//! 模块内部的 AI 端口：Jev（System-1 判断）与 LLM（System-2 生成）。
//!
//! 端口、调用记录和真实 HTTP 客户端都在共享基础设施 `ai_infra` 里；这里只定义本模块的
//! LLM 任务，并说明真实客户端怎么跑它们（模型档位、输出预算、JSON Schema）。
//! 流水线（`engine`）只认这两个端口：硬编码阶段接 `scripted` 的剧本，接入真实 AI 时换成
//! `ai_infra::live` 的客户端，流水线、阈值和钳制代码不动。

pub use ai_infra::ports::{
    AiError, AiState, ChoiceOption, Effort, JevAnswer, JevJudge, JevQuestion, JevQuestionKind,
    JevRequest, JevResponse, LlmGenerator, LlmProfile, ModelTier, OnTruncation, Usage,
};

use crate::schema;

/// LLM 的生成任务。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LlmTask {
    /// 把玩家的中文脑洞整理成一句英文摘要。
    SummarizeIdea,
    /// 把通过校验的脑洞设计成结构化性状补丁。
    DesignPatch,
    /// 基于当前生态危机发明一个涌现突变体 / 生态事件。
    InventMutation,
}

impl LlmTask {
    pub fn name(self) -> &'static str {
        match self {
            Self::SummarizeIdea => "summarize_idea",
            Self::DesignPatch => "design_patch",
            Self::InventMutation => "invent_mutation",
        }
    }
}

impl ai_infra::ports::LlmTask for LlmTask {
    fn name(self) -> &'static str {
        LlmTask::name(self)
    }

    /// 因地制宜选模型：
    /// - 摘要：Haiku、低 effort —— 只是把中文改写成一句英文，要快；
    /// - 设计补丁：Haiku、中 effort —— 兼顾质量与延迟；中文输出每字折算 token 更多，预算留足；
    /// - 发明突变：Sonnet、中 effort —— 更强的创意与一致性，且不在基因合成的延迟关键路径上。
    ///
    /// 输出被截断一律算失败：补丁和突变的数值、名字缺一不可，残缺的不能用。
    fn profile(self) -> LlmProfile {
        match self {
            Self::SummarizeIdea => LlmProfile {
                tier: ModelTier::Light,
                effort: Effort::Low,
                max_tokens: 800,
                fallback_max_tokens: 2000,
                on_truncation: OnTruncation::Fail,
            },
            Self::DesignPatch => LlmProfile {
                tier: ModelTier::Light,
                effort: Effort::Medium,
                max_tokens: 4000,
                fallback_max_tokens: 6000,
                on_truncation: OnTruncation::Fail,
            },
            Self::InventMutation => LlmProfile {
                tier: ModelTier::Strong,
                effort: Effort::Medium,
                max_tokens: 6000,
                fallback_max_tokens: 8000,
                on_truncation: OnTruncation::Fail,
            },
        }
    }

    fn output_schema(self) -> serde_json::Value {
        schema::for_task(self)
    }
}

/// 本模块的一次 LLM 生成请求。
pub type LlmRequest = ai_infra::ports::LlmRequest<LlmTask>;
