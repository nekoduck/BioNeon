//! 剧本 LLM：按任务从剧本库取出写好的内容，照真实 LLM 的输出格式写成 JSON 文本。

use std::sync::atomic::{AtomicUsize, Ordering};

use super::ideas;
use super::mutations::{PressureReading, Scene};
use crate::drafts::{self, IdeaSummaryDraft, PatchDraft};
use crate::ports::{AiError, AiState, LlmGenerator, LlmRequest, LlmTask};
use crate::prompts::keys;

/// 照剧本作答的 LLM。
#[derive(Debug, Default)]
pub struct ScriptedLlm {
    /// 已经发明过几次突变体：同一场景有多个变体时按它轮换。
    mutation_draws: AtomicUsize,
}

impl LlmGenerator<LlmTask> for ScriptedLlm {
    fn generate(&self, request: &LlmRequest) -> Result<String, AiError> {
        match request.task {
            LlmTask::SummarizeIdea => summarize(&request.state),
            LlmTask::DesignPatch => design_patch(&request.state),
            LlmTask::InventMutation => {
                let draw = self.mutation_draws.fetch_add(1, Ordering::Relaxed);
                invent_mutation(&request.state, draw)
            }
        }
    }
}

fn summarize(state: &AiState) -> Result<String, AiError> {
    let idea = state
        .get(keys::PLAYER_IDEA_ZH)
        .and_then(ideas::match_idea)
        .ok_or_else(|| {
            AiError::Unavailable(
                "硬编码剧本库没有收录这条脑洞（接入真实 LLM 后才能处理任意输入）".to_owned(),
            )
        })?;
    drafts::to_json(&IdeaSummaryDraft {
        summary_en: idea.summary_en.to_owned(),
    })
}

fn design_patch(state: &AiState) -> Result<String, AiError> {
    let patch = state
        .get(keys::PROPOSAL)
        .and_then(ideas::idea_by_summary)
        .and_then(|idea| idea.patch)
        .ok_or_else(|| AiError::Unavailable("硬编码剧本库没有为这条脑洞准备补丁".to_owned()))?;
    drafts::to_json(&PatchDraft {
        target_strain_id: String::new(),
        trait_name_zh: patch.trait_name_zh.to_owned(),
        mechanism_zh: patch.mechanism_zh.to_owned(),
        hidden_side_effect_zh: patch.hidden_side_effect_zh.to_owned(),
        fact_en: patch.fact_en.to_owned(),
        modifiers: patch.modifiers.into(),
    })
}

fn invent_mutation(state: &AiState, draw: usize) -> Result<String, AiError> {
    let reading = PressureReading::from_state(state)?;
    let draft = Scene::classify(&reading)
        .mutation_draft(&reading, draw)
        .ok_or_else(|| AiError::Unavailable("硬编码剧本库没有为这组环境准备突变体".to_owned()))?;
    drafts::to_json(&draft)
}
