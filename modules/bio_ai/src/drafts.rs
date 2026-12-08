//! LLM 结构化输出的草稿类型：LLM 返回 JSON 文本，在这里解析成强类型。
//!
//! 草稿只是建议：数值要先过 `policy` 的钳制，目标菌株要先核对是否还活着，才会进契约类型。
//!
//! 解析分三步：先按结构反序列化，再整理写法（[`Draft::normalize`]：中文里的半角标点换成全角），
//! 最后做语义自检（[`Draft::check`]）。
//! 结构化输出的 JSON Schema 管不住语义——它不支持 `minLength` 之类的约束，
//! 一份字段齐全但全是空字符串的 JSON 照样合法——所以“必填文本不能为空、`_zh` 字段确实是中文、补丁必须真的改了点什么”
//! 由 Code 在这里统一把关，剧本与真实两套后端走同一道检查。

use ai_infra::text::fullwidth_punctuation;
use contracts::StrainModifiers;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::ports::AiError;

/// LLM 草稿的语义自检：结构合法之外，内容也得是一份能用的产出。
pub trait Draft: Sized {
    /// 自检之前的整理：只动写法，不动内容。默认什么也不做。
    fn normalize(self) -> Self {
        self
    }

    /// 有问题时返回给人看的原因。
    fn check(&self) -> Result<(), String>;
}

/// 必填文本不能是空的（只有空白也算空）。
fn require_text(field: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        Err(format!("{field} 是空的"))
    } else {
        Ok(())
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}')
}

/// `_zh` 名称字段：非空，且确实是中文（至少有一个汉字；允许夹带菌株 ID）。
fn require_zh_name(field: &str, value: &str) -> Result<(), String> {
    require_text(field, value)?;
    if value.chars().any(is_cjk) {
        Ok(())
    } else {
        Err(format!("{field} 应该是中文，实际是：{value}"))
    }
}

/// `_zh` 散文字段：非空，且以中文为主（汉字不少于英文字母；允许夹带 ATP、菌株 ID 之类的词）。
fn require_zh_prose(field: &str, value: &str) -> Result<(), String> {
    require_text(field, value)?;
    let cjk = value.chars().filter(|c| is_cjk(*c)).count();
    let latin = value.chars().filter(char::is_ascii_alphabetic).count();
    if cjk > 0 && cjk >= latin {
        Ok(())
    } else {
        Err(format!("{field} 应该是中文，实际是：{value}"))
    }
}

/// 中文脑洞的英文摘要。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IdeaSummaryDraft {
    pub summary_en: String,
}

impl Draft for IdeaSummaryDraft {
    fn check(&self) -> Result<(), String> {
        require_text("summary_en", &self.summary_en)
    }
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

impl ModifiersDraft {
    /// 九个字段全是 0：这份补丁什么也没改。
    pub fn is_empty(&self) -> bool {
        [
            self.atp_cost,
            self.growth_rate,
            self.o2_delta,
            self.ch4_delta,
            self.toxin_clear_rate,
            self.radiation_resist,
            self.temp_min,
            self.temp_max,
            self.mutation_risk,
        ]
        .iter()
        .all(is_zero)
    }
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

impl PatchDraft {
    /// 三段中文的半角标点换成全角。
    fn normalized(mut self) -> Self {
        self.trait_name_zh = fullwidth_punctuation(self.trait_name_zh);
        self.mechanism_zh = fullwidth_punctuation(self.mechanism_zh);
        self.hidden_side_effect_zh = fullwidth_punctuation(self.hidden_side_effect_zh);
        self
    }

    /// 文本必填、修正不能全为 0。目标菌株 ID 只在突变补丁里必填，见 [`MutationDraft`]。
    fn check_content(&self) -> Result<(), String> {
        require_zh_name("trait_name_zh", &self.trait_name_zh)?;
        require_zh_prose("mechanism_zh", &self.mechanism_zh)?;
        require_zh_prose("hidden_side_effect_zh", &self.hidden_side_effect_zh)?;
        require_text("fact_en", &self.fact_en)?;
        if self.modifiers.is_empty() {
            return Err("modifiers 全是 0，补丁什么也没改".to_owned());
        }
        Ok(())
    }
}

impl Draft for PatchDraft {
    fn normalize(self) -> Self {
        self.normalized()
    }

    fn check(&self) -> Result<(), String> {
        self.check_content()
    }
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

impl Draft for MutationDraft {
    fn normalize(mut self) -> Self {
        self.name_zh = fullwidth_punctuation(self.name_zh);
        self.description_zh = fullwidth_punctuation(self.description_zh);
        self.patches = self
            .patches
            .into_iter()
            .map(PatchDraft::normalized)
            .collect();
        self
    }

    fn check(&self) -> Result<(), String> {
        require_zh_name("name_zh", &self.name_zh)?;
        require_zh_prose("description_zh", &self.description_zh)?;
        require_text("fact_en", &self.fact_en)?;
        for (index, patch) in self.patches.iter().enumerate() {
            let position = index + 1;
            require_text("target_strain_id", &patch.target_strain_id)
                .and_then(|()| patch.check_content())
                .map_err(|reason| format!("第 {position} 个补丁：{reason}"))?;
        }
        Ok(())
    }
}

/// 把 LLM 返回的 JSON 文本解析成草稿：结构不符或语义自检不过，都是 `AiError::InvalidResponse`。
pub fn parse<T: DeserializeOwned + Draft>(json: &str) -> Result<T, AiError> {
    let draft: T =
        serde_json::from_str(json).map_err(|error| AiError::InvalidResponse(error.to_string()))?;
    let draft = draft.normalize();
    draft.check().map_err(AiError::InvalidResponse)?;
    Ok(draft)
}

/// 把草稿写成 JSON 文本（剧本 LLM 用它产出和真实 LLM 同样格式的输出）。
pub fn to_json<T: Serialize>(draft: &T) -> Result<String, AiError> {
    serde_json::to_string(draft).map_err(|error| AiError::InvalidResponse(error.to_string()))
}

/// 某个任务的回包，模块收不收：收下时为 `None`，不收时是原因。
///
/// 调用记录只知道“请求发出去了、回包到了”。回包到了却过不了上面的草稿校验时，模块按规则降级，
/// 调用记录本身看不出原因；编排器记账时用它把原因补上。
pub fn rejection(task: crate::ports::LlmTask, json: &str) -> Option<AiError> {
    use crate::ports::LlmTask;
    let outcome = match task {
        LlmTask::SummarizeIdea => parse::<IdeaSummaryDraft>(json).map(|_| ()),
        LlmTask::DesignPatch => parse::<PatchDraft>(json).map(|_| ()),
        LlmTask::InventMutation => parse::<MutationDraft>(json).map(|_| ()),
    };
    outcome.err()
}
