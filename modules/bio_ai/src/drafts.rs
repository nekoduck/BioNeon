//! LLM 结构化输出的草稿类型：LLM 返回 JSON 文本，在这里解析成强类型。
//!
//! 草稿只是建议：数值要先过 `policy` 的钳制，目标菌株要先核对是否还活着，才会进契约类型。

use contracts::StrainModifiers;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::ports::AiError;

/// 中文脑洞的英文摘要。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IdeaSummaryDraft {
    pub summary_en: String,
}

/// 属性修正草稿：LLM 可以只写非零字段，缺的按 0 处理；写回 JSON 时同样省略为 0 的字段。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModifiersDraft {
    #[serde(skip_serializing_if = "is_zero")]
    pub atp_cost: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub growth_rate: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub o2_delta: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub ch4_delta: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub toxin_clear_rate: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub radiation_resist: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub temp_min: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub temp_max: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub mutation_risk: f64,
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

impl From<StrainModifiers> for ModifiersDraft {
    fn from(modifiers: StrainModifiers) -> Self {
        Self {
            atp_cost: modifiers.atp_cost,
            growth_rate: modifiers.growth_rate,
            o2_delta: modifiers.o2_delta,
            ch4_delta: modifiers.ch4_delta,
            toxin_clear_rate: modifiers.toxin_clear_rate,
            radiation_resist: modifiers.radiation_resist,
            temp_min: modifiers.temp_min,
            temp_max: modifiers.temp_max,
            mutation_risk: modifiers.mutation_risk,
        }
    }
}

impl From<ModifiersDraft> for StrainModifiers {
    fn from(draft: ModifiersDraft) -> Self {
        Self {
            atp_cost: draft.atp_cost,
            growth_rate: draft.growth_rate,
            o2_delta: draft.o2_delta,
            ch4_delta: draft.ch4_delta,
            toxin_clear_rate: draft.toxin_clear_rate,
            radiation_resist: draft.radiation_resist,
            temp_min: draft.temp_min,
            temp_max: draft.temp_max,
            mutation_risk: draft.mutation_risk,
        }
    }
}

/// 性状补丁草稿。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatchDraft {
    /// 目标菌株 ID。玩家魔改时不用填（目标就是基础菌株）；突变补丁必须填一个活着的菌株。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target_strain_id: String,
    pub trait_name_zh: String,
    pub mechanism_zh: String,
    pub hidden_side_effect_zh: String,
    pub fact_en: String,
    #[serde(default)]
    pub modifiers: ModifiersDraft,
}

/// 涌现突变 / 生态事件草稿。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MutationDraft {
    pub name_zh: String,
    pub description_zh: String,
    pub fact_en: String,
    #[serde(default)]
    pub patches: Vec<PatchDraft>,
}

/// 把 LLM 返回的 JSON 文本解析成草稿；结构不符即 `AiError::InvalidResponse`。
pub fn parse<T: DeserializeOwned>(json: &str) -> Result<T, AiError> {
    serde_json::from_str(json).map_err(|error| AiError::InvalidResponse(error.to_string()))
}

/// 把草稿写成 JSON 文本（剧本 LLM 用它产出和真实 LLM 同样格式的输出）。
pub fn to_json<T: Serialize>(draft: &T) -> Result<String, AiError> {
    serde_json::to_string(draft).map_err(|error| AiError::InvalidResponse(error.to_string()))
}
