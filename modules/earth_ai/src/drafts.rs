//! LLM 结构化输出的草稿类型：LLM 返回 JSON 文本，在这里解析成强类型。
//!
//! 草稿只是台词和摘要：钱和情绪值由 Code 查表结算，LLM 的输出改不了账本。
//!
//! 解析分两步：先按结构反序列化，再做语义自检（[`Draft::check`]）——必填文本不能为空、
//! `_zh` 字段确实是中文、头条正好两条。剧本与真实两套后端走同一道检查。

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::ports::AiError;

/// 一份头条草稿里的头条条数：两条立场不同的头条。
pub const HEADLINE_COUNT: usize = 2;

/// LLM 草稿的语义自检：结构合法之外，内容也得是一份能用的产出。
pub trait Draft: Sized {
    /// 检查之前的整理（如把空字符串的可选段落当作没写）。默认原样返回。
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

/// `_zh` 散文字段：非空，且以中文为主（汉字不少于英文字母；允许夹带 ApexVC、Dr. Chen 之类的词）。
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

/// 承诺不涉及行星读数、或没有可验收目标时的写法。
pub const NO_TARGET: &str = "none";

/// 发言里的一条承诺。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromiseDraft {
    /// 玩家的原话（承诺所在的那一句）。
    pub quote_zh: String,
    /// 承诺内容的英文短语，接在 “promised to” 后面。
    pub claim_en: String,
    /// 几年内兑现；没给期限时为 0 或省略。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_in_years: Option<u32>,
    /// 承诺针对的行星读数（`PlanetSnapshot` 的字段名）；不涉及读数时为 `none`。
    #[serde(default = "no_target")]
    pub metric: String,
    /// 目标写法：`at_least` / `at_most` / `times`（相对立下承诺时的倍数）/ `none`。
    #[serde(default = "no_target")]
    pub target_kind: String,
    /// 目标数值；`target_kind` 为 `none` 时不看。
    #[serde(default)]
    pub target_value: f64,
}

fn no_target() -> String {
    NO_TARGET.to_owned()
}

impl PromiseDraft {
    /// 期限：0 年按“没给期限”算。
    pub fn deadline_years(&self) -> Option<u32> {
        self.due_in_years.filter(|years| *years > 0)
    }
}

/// 发布会发言的英文摘要，以及其中带期限的承诺。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatementBriefDraft {
    pub summary_en: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub promises: Vec<PromiseDraft>,
}

impl Draft for StatementBriefDraft {
    /// 结构化输出偶尔多吐一条没有原话的空条目：没有原话就翻不了旧账，当作没写。
    fn normalize(mut self) -> Self {
        self.promises
            .retain(|promise| !promise.quote_zh.trim().is_empty());
        self
    }

    fn check(&self) -> Result<(), String> {
        require_text("summary_en", &self.summary_en)?;
        for (index, promise) in self.promises.iter().enumerate() {
            let position = index + 1;
            require_zh_prose("quote_zh", &promise.quote_zh)
                .and_then(|()| require_text("claim_en", &promise.claim_en))
                .map_err(|reason| format!("第 {position} 条承诺：{reason}"))?;
        }
        Ok(())
    }
}

/// 回合剧场：两条头条、一条评论，按需附科学家反馈和质询方开场白。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TheatreDraft {
    pub headlines_zh: Vec<String>,
    pub comment_zh: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scientist_feedback_zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crisis_opening_zh: Option<String>,
}

impl TheatreDraft {
    /// 结构化输出里“不用写”的段落是空字符串：一律当作没写。
    fn normalized(mut self) -> Self {
        let drop_empty = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
        self.scientist_feedback_zh = drop_empty(self.scientist_feedback_zh);
        self.crisis_opening_zh = drop_empty(self.crisis_opening_zh);
        self
    }
}

impl Draft for TheatreDraft {
    fn normalize(self) -> Self {
        self.normalized()
    }

    fn check(&self) -> Result<(), String> {
        if self.headlines_zh.len() != HEADLINE_COUNT {
            return Err(format!(
                "headlines_zh 应该正好 {HEADLINE_COUNT} 条，实际 {} 条",
                self.headlines_zh.len()
            ));
        }
        for headline in &self.headlines_zh {
            require_zh_prose("headlines_zh", headline)?;
        }
        require_zh_prose("comment_zh", &self.comment_zh)?;
        if let Some(feedback) = &self.scientist_feedback_zh {
            require_zh_prose("scientist_feedback_zh", feedback)?;
        }
        if let Some(opening) = &self.crisis_opening_zh {
            require_zh_prose("crisis_opening_zh", opening)?;
        }
        Ok(())
    }
}

/// 质询辩护的英文摘要。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DefenseBriefDraft {
    pub summary_en: String,
}

impl Draft for DefenseBriefDraft {
    fn check(&self) -> Result<(), String> {
        require_text("summary_en", &self.summary_en)
    }
}

/// 质询方的回复。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HearingReplyDraft {
    pub reply_zh: String,
}

impl Draft for HearingReplyDraft {
    fn check(&self) -> Result<(), String> {
        require_zh_prose("reply_zh", &self.reply_zh)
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
