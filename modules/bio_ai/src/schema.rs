//! Claude 结构化输出用的 JSON Schema，字段与 `drafts` 的草稿类型一一对应。
//!
//! 全部字段必填，九个修正数值也是：不变的写 0。修正字段若是可选的（“为 0 就省略”），
//! 模型常把考虑过的字段照样列出来，又不愿写 0，就写出 0.0001 这类“近似零”，
//! 在受约束解码下还会卡进无限长的数字串（实测出现过，直到输出预算耗尽）。全部必填、
//! 明确写 0，就没有这个两难。“至少改了一项”只由 Code 的语义自检把关，不压给生成侧。
//!
//! 结构化输出不支持 `minLength` / `minimum` / `maximum` 这类约束，语义要求只能写进每个字段的
//! `description`：说明文字取自 `prompts::field_docs`，修正字段的含义和区间取自 `policy`，
//! 和任务指令同一个出处。“文本不能为空、补丁不能全为 0”由 `drafts::Draft::check` 在 Code 侧把关。

use serde_json::{Map, Value, json};

use crate::policy::{self, ModifierField, ModifierLimits};
use crate::ports::LlmTask;
use crate::prompts::{field_docs, modifier_doc_en};

/// 某个任务的输出 schema。
pub fn for_task(task: LlmTask) -> Value {
    match task {
        LlmTask::SummarizeIdea => summary(),
        LlmTask::DesignPatch => patch(false, &policy::SYNTHESIS_LIMITS),
        LlmTask::InventMutation => mutation(),
    }
}

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn summary() -> Value {
    json!({
        "type": "object",
        "properties": { "summary_en": text(field_docs::SUMMARY_EN) },
        "required": ["summary_en"],
        "additionalProperties": false
    })
}

/// 九个修正字段，全部必填的 number（不变写 0），每个都带含义与区间说明。
fn modifiers(limits: &ModifierLimits) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for field in ModifierField::ALL {
        properties.insert(
            field.json_key().to_owned(),
            json!({ "type": "number", "description": modifier_doc_en(field, limits) }),
        );
        required.push(field.json_key());
    }
    json!({
        "type": "object",
        "description": field_docs::MODIFIERS,
        "properties": Value::Object(properties),
        "required": required,
        "additionalProperties": false
    })
}

/// 一份性状补丁。`with_target` 为真时带上必填的目标菌株 ID（突变补丁用）；
/// 玩家魔改的补丁不带目标，由 Code 落到基础菌株上。
fn patch(with_target: bool, limits: &ModifierLimits) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    if with_target {
        properties.insert(
            "target_strain_id".to_owned(),
            text(field_docs::TARGET_STRAIN_ID),
        );
        required.push("target_strain_id");
    }
    for (name, description) in [
        ("trait_name_zh", field_docs::TRAIT_NAME_ZH),
        ("mechanism_zh", field_docs::MECHANISM_ZH),
        ("hidden_side_effect_zh", field_docs::HIDDEN_SIDE_EFFECT_ZH),
        ("fact_en", field_docs::PATCH_FACT_EN),
    ] {
        properties.insert(name.to_owned(), text(description));
        required.push(name);
    }
    properties.insert("modifiers".to_owned(), modifiers(limits));
    required.push("modifiers");
    json!({
        "type": "object",
        "properties": Value::Object(properties),
        "required": required,
        "additionalProperties": false
    })
}

fn mutation() -> Value {
    json!({
        "type": "object",
        "properties": {
            "name_zh": text(field_docs::MUTATION_NAME_ZH),
            "description_zh": text(field_docs::DESCRIPTION_ZH),
            "fact_en": text(field_docs::MUTATION_FACT_EN),
            "patches": {
                "type": "array",
                "description": field_docs::PATCHES,
                "items": patch(true, &policy::MUTATION_LIMITS)
            }
        },
        "required": ["name_zh", "description_zh", "fact_en", "patches"],
        "additionalProperties": false
    })
}
