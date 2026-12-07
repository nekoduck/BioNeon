//! AI 调用记录：共享基础设施 `ai_infra::trace` 落到本模块的任务类型上。
//!
//! 体验台靠它展示 Jev 的原始回答（包括没触发突变、接口只返回 `None` 的时候），并统计延迟。
//! 记录不参与流水线的任何判断。

use crate::ports::LlmTask;

/// 一次 AI 调用。
pub type AiCall = ai_infra::trace::AiCall<LlmTask>;
/// 可共享的调用记录。
pub type TraceLog = ai_infra::trace::TraceLog<LlmTask>;
/// 带记录的 Jev。
pub type TracedJev = ai_infra::trace::TracedJev<LlmTask>;
/// 带记录的 LLM。
pub type TracedLlm = ai_infra::trace::TracedLlm<LlmTask>;
