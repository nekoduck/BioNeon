//! 剧本 Jev：按问题的键作答。基因魔改的分数查脑洞表，突变压力按固定规则归场景。

use super::ideas::{self, ScriptedIdea};
use super::mutations::{PressureReading, Scene};
use crate::ports::{AiError, AiState, JevAnswer, JevJudge, JevRequest, JevResponse};
use crate::prompts::keys;

/// 质检的固定回答：剧本里的突变体草稿，数字全部取自 state，不会违背星球事实。
const QC_CONTRADICTS_FACTS: f64 = 0.04;
/// 质检的固定回答：剧本只给活着的菌株写补丁，提到本土菌的突变体只出现在本土菌还活着的场景里。
const QC_MENTIONS_EXTINCT: f64 = 0.03;

/// 照剧本作答的 Jev。
#[derive(Debug, Clone, Copy, Default)]
pub struct ScriptedJev;

impl JevJudge for ScriptedJev {
    fn fan_out(&self, request: &JevRequest) -> Result<JevResponse, AiError> {
        let mut response = JevResponse::new();
        for question in &request.questions {
            response = response.with(&question.key, answer(&request.state, &question.key)?);
        }
        Ok(response)
    }
}

fn noul(probability: f64) -> JevAnswer {
    JevAnswer::Noul { probability }
}

fn score(level: u8) -> JevAnswer {
    JevAnswer::Score { level }
}

/// state 里的英文摘要对应的脑洞剧本。
fn idea(state: &AiState) -> Result<&'static ScriptedIdea, AiError> {
    state
        .get(keys::PROPOSAL)
        .and_then(ideas::idea_by_summary)
        .ok_or_else(|| AiError::Unavailable("硬编码剧本库没有收录这条英文摘要".to_owned()))
}

/// state 里的事实对应的压力场景。
fn scene(state: &AiState) -> Result<Scene, AiError> {
    Ok(Scene::classify(&PressureReading::from_state(state)?))
}

fn answer(state: &AiState, key: &str) -> Result<JevAnswer, AiError> {
    Ok(match key {
        keys::IS_GODMODE_CHEAT => noul(idea(state)?.verdict.is_godmode_cheat),
        keys::SCIENTIFIC_PLAUSIBILITY => score(idea(state)?.verdict.scientific_plausibility),
        keys::ATP_PENALTY_TIER => score(idea(state)?.verdict.atp_penalty_tier),
        keys::MUTATION_INSTABILITY => score(idea(state)?.verdict.mutation_instability),
        keys::ETHICAL_CONTROVERSY => noul(idea(state)?.verdict.ethical_controversy),
        keys::ESCALATE_MUTATION => noul(scene(state)?.pressure()),
        keys::MUTATION_DIRECTION => JevAnswer::Choice {
            choice: scene(state)?.direction().to_owned(),
        },
        keys::COLLAPSE_RISK => score(scene(state)?.collapse_risk()),
        keys::CONTRADICTS_PLANET_FACTS => noul(QC_CONTRADICTS_FACTS),
        keys::MENTIONS_EXTINCT_SPECIES => noul(QC_MENTIONS_EXTINCT),
        other => {
            return Err(AiError::Unavailable(format!(
                "硬编码剧本库没有收录问题 {other}"
            )));
        }
    })
}
