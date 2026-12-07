//! 模块内部的 AI 端口：Jev（System-1 判断）与 LLM（System-2 生成）。
//!
//! 端口、调用记录和真实 HTTP 客户端都在共享基础设施 `ai_infra` 里；这里只定义本模块的
//! LLM 任务，并说明真实客户端怎么跑它们（模型档位、输出预算、JSON Schema）。
//! 流水线（`engine`）只认这两个端口：硬编码阶段接 `scripted` 的剧本，接入真实 AI 时换成
//! `ai_infra::live` 的客户端，流水线、阈值和结算代码不动。

pub use ai_infra::ports::{
    AiError, AiState, ChoiceOption, Effort, JevAnswer, JevJudge, JevQuestion, JevQuestionKind,
    JevRequest, JevResponse, LlmGenerator, LlmProfile, ModelTier,
};

use crate::schema;

/// LLM 的生成任务。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LlmTask {
    /// 把玩家的中文发布会发言整理成英文摘要，并摘出其中带期限的承诺。
    BriefStatement,
    /// 回合剧场：2 条不同立场的头条 + 1 条尖锐评论，按需附科学家反馈和质询方开场白。
    TurnTheatre,
    /// 把玩家在质询 / 听证会上的中文辩护整理成英文摘要。
    BriefDefense,
    /// 扮演 VC 合伙人或听证主席，回复玩家的辩护。
    HearingReply,
}

impl LlmTask {
    pub fn name(self) -> &'static str {
        match self {
            Self::BriefStatement => "brief_statement",
            Self::TurnTheatre => "turn_theatre",
            Self::BriefDefense => "brief_defense",
            Self::HearingReply => "hearing_reply",
        }
    }
}

impl ai_infra::ports::LlmTask for LlmTask {
    fn name(self) -> &'static str {
        LlmTask::name(self)
    }

    /// 因地制宜选模型：
    /// - 两个摘要任务（发言、辩护）：Haiku、低 effort —— 只是改写成英文、摘出承诺；
    /// - 回合剧场、质询方回复：Sonnet、中 effort —— 头条、科学家、VC 和听证主席的台词就是
    ///   玩家读到的故事，要犀利、要贴着账本的事实写。中文输出每字折算 token 更多，预算留足。
    fn profile(self) -> LlmProfile {
        match self {
            Self::BriefStatement => LlmProfile {
                tier: ModelTier::Light,
                effort: Effort::Low,
                max_tokens: 1500,
                fallback_max_tokens: 3000,
            },
            Self::BriefDefense => LlmProfile {
                tier: ModelTier::Light,
                effort: Effort::Low,
                max_tokens: 800,
                fallback_max_tokens: 2000,
            },
            Self::TurnTheatre => LlmProfile {
                tier: ModelTier::Strong,
                effort: Effort::Medium,
                max_tokens: 4000,
                fallback_max_tokens: 6000,
            },
            Self::HearingReply => LlmProfile {
                tier: ModelTier::Strong,
                effort: Effort::Medium,
                max_tokens: 2000,
                fallback_max_tokens: 4000,
            },
        }
    }

    fn output_schema(self) -> serde_json::Value {
        schema::for_task(self)
    }
}

/// 本模块的一次 LLM 生成请求。
pub type LlmRequest = ai_infra::ports::LlmRequest<LlmTask>;
