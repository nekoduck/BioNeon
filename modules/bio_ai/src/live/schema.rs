//! Claude 结构化输出用的 JSON Schema，字段与 `drafts` 的草稿类型一一对应。
//!
//! 修正数值全部可选（“省略为 0 的字段”），所以 schema 里不把它们列进 required；
//! 其余文本字段必填。

use serde_json::{Value, json};

use crate::ports::LlmTask;

/// 某个任务的输出 schema。
pub fn for_task(task: LlmTask) -> Value {
    match task {
        LlmTask::SummarizeIdea => summary(),
        LlmTask::DesignPatch => patch(false),
        LlmTask::InventMutation => mutation(),
    }
}

fn summary() -> Value {
    json!({
        "type": "object",
        "properties": { "summary_en": { "type": "string" } },
        "required": ["summary_en"],
        "additionalProperties": false
    })
}

/// 九个修正字段，全部可选的 number。
fn modifiers() -> Value {
    let fields = [
        "atp_cost",
        "growth_rate",
        "o2_delta",
        "ch4_delta",
        "toxin_clear_rate",
        "radiation_resist",
        "temp_min",
        "temp_max",
        "mutation_risk",
    ];
    let mut properties = serde_json::Map::new();
    for field in fields {
        properties.insert(field.to_owned(), json!({ "type": "number" }));
    }
    json!({
        "type": "object",
        "properties": Value::Object(properties),
        "additionalProperties": false
    })
}

/// 一份性状补丁。`with_target` 为真时带上必填的目标菌株 ID（突变补丁用）；
/// 玩家魔改的补丁不带目标，由 Code 落到基础菌株上。
fn patch(with_target: bool) -> Value {
    let mut properties = serde_json::Map::new();
    if with_target {
        properties.insert("target_strain_id".to_owned(), json!({ "type": "string" }));
    }
    for (name, _) in [
        ("trait_name_zh", ()),
        ("mechanism_zh", ()),
        ("hidden_side_effect_zh", ()),
        ("fact_en", ()),
    ] {
        properties.insert(name.to_owned(), json!({ "type": "string" }));
    }
    properties.insert("modifiers".to_owned(), modifiers());

    let mut required = vec![
        "trait_name_zh",
        "mechanism_zh",
        "hidden_side_effect_zh",
        "fact_en",
        "modifiers",
    ];
    if with_target {
        required.insert(0, "target_strain_id");
    }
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
            "name_zh": { "type": "string" },
            "description_zh": { "type": "string" },
            "fact_en": { "type": "string" },
            "patches": { "type": "array", "items": patch(true) }
        },
        "required": ["name_zh", "description_zh", "fact_en", "patches"],
        "additionalProperties": false
    })
}
