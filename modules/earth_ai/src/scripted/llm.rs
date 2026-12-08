//! 剧本 LLM：按任务从剧本库取出写好的内容，照真实 LLM 的输出格式写成 JSON 文本。

use super::scenes::TheatreReading;
use super::{defenses, hearing, newsroom, scientists, statements};
use crate::drafts::{self, HearingReplyDraft, TheatreDraft};
use crate::ports::{AiError, AiState, LlmGenerator, LlmRequest, LlmTask};
use crate::prompts::keys;

/// 照剧本作答的 LLM。
#[derive(Debug, Clone, Copy, Default)]
pub struct ScriptedLlm;

impl LlmGenerator<LlmTask> for ScriptedLlm {
    fn generate(&self, request: &LlmRequest) -> Result<String, AiError> {
        let state = &request.state;
        match request.task {
            LlmTask::BriefStatement => {
                drafts::to_json(&statements::brief(need(state, keys::PLAYER_STATEMENT_ZH)?))
            }
            LlmTask::TurnTheatre => theatre(state),
            LlmTask::BriefDefense => {
                drafts::to_json(&defenses::brief(need(state, keys::PLAYER_DEFENSE_ZH)?))
            }
            LlmTask::HearingReply => drafts::to_json(&HearingReplyDraft {
                reply_zh: hearing::reply(state)?,
            }),
        }
    }
}

fn need<'a>(state: &'a AiState, key: &str) -> Result<&'a str, AiError> {
    state
        .get(key)
        .ok_or_else(|| AiError::Unavailable(format!("硬编码剧本读不到 state 里的 {key}")))
}

/// 回合剧场：两条头条、一条评论；Code 点了名才写科学家和质询方的开场白。
fn theatre(state: &AiState) -> Result<String, AiError> {
    let reading = TheatreReading::from_state(state)?;
    let coverage = newsroom::cover(&reading);
    drafts::to_json(&TheatreDraft {
        headlines_zh: coverage.headlines.to_vec(),
        inquiry_opening_zh: reading.crisis.map(|cue| hearing::opening(&reading, cue)),
        scientist_feedback_zh: reading
            .scientist
            .map(|cue| scientists::feedback(&reading, cue)),
        sharp_comment_zh: coverage.comment,
    })
}
