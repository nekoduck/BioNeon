//! Claude 结构化输出用的 JSON Schema，字段与 `drafts` 的草稿类型一一对应。
//!
//! 全部字段必填（结构化输出下，可选字段常被模型写成似是而非的占位值）：
//! - 承诺没有期限时 `due_in_years` 写 0，不涉及行星读数时 `metric` / `target_kind` 写 `none`、
//!   `target_value` 写 0；
//! - 回合剧场里不用写的段落（没有科学家出声、没有质询）写空字符串，Code 当作没写。
//!
//! 结构化输出不支持 `minLength` / `minimum` / `maxItems` 这类约束，语义要求写进每个字段的
//! `description`（取自 `prompts::field_docs`，和任务指令同一个出处），
//! “文本不能为空、头条正好两条、`_zh` 是中文”由 `drafts::Draft::check` 在 Code 侧把关。

use serde_json::{Value, json};

use crate::drafts::NO_TARGET;
use crate::ledger::{PlanetMetric, TARGET_AT_LEAST, TARGET_AT_MOST, TARGET_TIMES};
use crate::ports::LlmTask;
use crate::prompts::field_docs;

/// 某个任务的输出 schema。
pub fn for_task(task: LlmTask) -> Value {
    match task {
        LlmTask::BriefStatement => statement_brief(),
        LlmTask::TurnTheatre => theatre(),
        LlmTask::BriefDefense => object(&[("summary_en", text(field_docs::DEFENSE_SUMMARY_EN))]),
        LlmTask::HearingReply => object(&[("reply_zh", text(field_docs::REPLY_ZH))]),
    }
}

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn one_of(description: &str, options: &[&str]) -> Value {
    json!({ "type": "string", "enum": options, "description": description })
}

/// 全部字段必填、不许多余字段的对象。
fn object(fields: &[(&str, Value)]) -> Value {
    let properties: serde_json::Map<String, Value> = fields
        .iter()
        .map(|(name, schema)| ((*name).to_owned(), schema.clone()))
        .collect();
    let required: Vec<&str> = fields.iter().map(|(name, _)| *name).collect();
    json!({
        "type": "object",
        "properties": Value::Object(properties),
        "required": required,
        "additionalProperties": false
    })
}

fn statement_brief() -> Value {
    let mut metrics: Vec<&str> = PlanetMetric::ALL
        .iter()
        .map(|metric| metric.key())
        .collect();
    metrics.push(NO_TARGET);
    let promise = object(&[
        ("quote_zh", text(field_docs::PROMISE_QUOTE_ZH)),
        ("claim_en", text(field_docs::PROMISE_CLAIM_EN)),
        (
            "due_in_years",
            json!({ "type": "integer", "description": field_docs::PROMISE_DUE_IN_YEARS }),
        ),
        ("metric", one_of(field_docs::PROMISE_METRIC, &metrics)),
        (
            "target_kind",
            one_of(
                field_docs::PROMISE_TARGET_KIND,
                &[TARGET_AT_LEAST, TARGET_AT_MOST, TARGET_TIMES, NO_TARGET],
            ),
        ),
        (
            "target_value",
            json!({ "type": "number", "description": field_docs::PROMISE_TARGET_VALUE }),
        ),
    ]);
    object(&[
        ("summary_en", text(field_docs::STATEMENT_SUMMARY_EN)),
        (
            "promises",
            json!({ "type": "array", "description": field_docs::PROMISES, "items": promise }),
        ),
    ])
}

/// 回合剧场。字段名是特意取的：结构化输出按字段名的字典序写各段，写出来的先后就是这里的先后
/// （原因见 [`crate::drafts::TheatreDraft`]）。
fn theatre() -> Value {
    object(&[
        (
            "headlines_zh",
            json!({
                "type": "array",
                "description": field_docs::HEADLINES_ZH,
                "items": { "type": "string" }
            }),
        ),
        ("inquiry_opening_zh", text(field_docs::INQUIRY_OPENING_ZH)),
        (
            "scientist_feedback_zh",
            text(field_docs::SCIENTIST_FEEDBACK_ZH),
        ),
        ("sharp_comment_zh", text(field_docs::SHARP_COMMENT_ZH)),
    ])
}
