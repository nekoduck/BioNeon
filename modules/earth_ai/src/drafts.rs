//! LLM 结构化输出的草稿类型：LLM 返回 JSON 文本，在这里解析成强类型。
//!
//! 草稿只是台词和摘要：钱和情绪值由 Code 查表结算，LLM 的输出改不了账本。
//!
//! 解析分两步：先按结构反序列化，再做语义自检（[`Draft::check`]）——必填文本不能为空、
//! `_zh` 字段确实是中文、头条正好两条。剧本与真实两套后端走同一道检查。
//!
//! 检查之前先整理（[`Draft::normalize`]）：真实 LLM 偶尔在文字里夹带看不见的字符、JSON 的收尾符号，
//! 或者在一段台词的末尾收不住、拖出一长串结束语。这些在这里去掉，台词的内容不改。

use ai_infra::text::fullwidth_punctuation;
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

/// 科学家随口一说（`remark`）超过这么多字就按“写失控了”处理（见 [`rein_in`]）。
/// 真实 LLM 的四百来段样本里，正常的九成不到 120 个字，最长的不到 180 个字。
const REMARK_RUNAWAY_CHARS: usize = 200;
/// 写失控的随口一说只留开头这么多字以内的整句：失控的样本里，有内容的部分都在这个范围内。
const REMARK_KEPT_CHARS: usize = 140;
/// 科学家的内部邮件（`open_conflict`）超过这么多字就按“写失控了”处理。正常的最长 217 个字。
const EMAIL_RUNAWAY_CHARS: usize = 300;
/// 写失控的内部邮件只留开头这么多字以内的整句。
const EMAIL_KEPT_CHARS: usize = 220;
/// 短评超过这么多字就按“写失控了”处理。短评只有一句话，正常的最长 102 个字。
const COMMENT_RUNAWAY_CHARS: usize = 160;
/// 写失控的短评只留开头这么多字以内的整句。
const COMMENT_KEPT_CHARS: usize = 110;
/// 质询方的开场白和回复超过这么多字就按“写失控了”处理。正常的最长 249 个字。
const INQUISITOR_RUNAWAY_CHARS: usize = 400;
/// 写失控的质询方台词只留开头这么多字以内的整句。
const INQUISITOR_KEPT_CHARS: usize = 280;

/// 看不见的字符：软连字符、零宽空格、方向控制符之类。
fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{FEFF}'
    )
}

/// 去掉看不见的字符。真实 LLM 偶尔拿一长串零宽空格垫在一段话的末尾。
fn strip_invisible(text: String) -> String {
    if !text.chars().any(is_invisible) {
        return text;
    }
    let visible: String = text.chars().filter(|c| !is_invisible(*c)).collect();
    visible.trim_end().to_owned()
}

fn is_sentence_end(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '!' | '?')
}

/// 紧跟在句末标点后面、仍然算在这一句里的符号。
fn is_closing_mark(c: char) -> bool {
    matches!(c, '”' | '’' | '"' | '）' | ')' | ']' | '】' | '」' | '』')
}

/// 引号、括号的嵌套深度变化：左半边 +1，右半边 -1。直引号分不出左右，不算。
fn nesting_step(c: char) -> i32 {
    match c {
        '“' | '（' | '(' | '[' | '【' | '「' | '『' => 1,
        '”' | '）' | ')' | ']' | '】' | '」' | '』' => -1,
        _ => 0,
    }
}

/// 一句话收尾的地方。
struct SentenceEnd {
    /// 这一句（连同紧跟着的引号、括号）结束处的字节位置。
    end: usize,
    /// 从开头到这里一共多少个字。
    chars_so_far: usize,
    /// 这一句自己有多少个字（空白不算）。
    chars: usize,
    /// 到这里引号、括号是不是都闭合了。
    closed: bool,
}

/// 把一段话按句末标点切开。只有标点、没有实字的“句子”（失控时垫出来的“??? ????”）不算一句，
/// 并进后面那一句。
fn sentence_ends(text: &str) -> Vec<SentenceEnd> {
    let mut ends = Vec::new();
    let mut depth = 0;
    let mut has_words = false;
    let mut sentence_chars = 0;
    let mut chars = text.char_indices().enumerate().peekable();
    while let Some((position, (index, c))) = chars.next() {
        depth += nesting_step(c);
        if !c.is_whitespace() {
            sentence_chars += 1;
        }
        if !is_sentence_end(c) {
            has_words |= c.is_alphanumeric();
            continue;
        }
        let mut end = index + c.len_utf8();
        let mut chars_so_far = position + 1;
        while let Some(&(next_position, (next_index, next))) = chars.peek() {
            if !(is_sentence_end(next) || is_closing_mark(next)) {
                break;
            }
            depth += nesting_step(next);
            sentence_chars += 1;
            end = next_index + next.len_utf8();
            chars_so_far = next_position + 1;
            chars.next();
        }
        if !has_words {
            continue;
        }
        ends.push(SentenceEnd {
            end,
            chars_so_far,
            chars: sentence_chars,
            closed: depth <= 0,
        });
        has_words = false;
        sentence_chars = 0;
    }
    ends
}

/// 连着这么多句都是短句，就算失控垫出来的尾巴（“就这样。散会。再见。完毕。”）。
const FILLER_RUN: usize = 3;
/// 不超过这么多字（连标点）的算短句。
const FILLER_SENTENCE_CHARS: usize = 6;

/// `text` 开头的若干整句，总长不超过 `max_chars` 个字。
///
/// 第一句之后，从第一串连着的短句起都不要（那是失控垫出来的尾巴）。剩下的优先在引号、括号都已闭合的
/// 句末断开；没有这样的句末，就取上限以内的最后一个句末；第一句就超过上限时留下第一句；
/// 整段没有句末标点时按字数硬截。
fn leading_sentences(text: &str, max_chars: usize) -> &str {
    let ends = sentence_ends(text);
    let filler_start = ends
        .windows(FILLER_RUN)
        .skip(1)
        .position(|run| {
            run.iter()
                .all(|sentence| sentence.chars <= FILLER_SENTENCE_CHARS)
        })
        .map_or(ends.len(), |offset| offset + 1);
    let kept = &ends[..filler_start];
    let within = || {
        kept.iter()
            .take_while(|sentence| sentence.chars_so_far <= max_chars)
    };
    let cut = within()
        .filter(|sentence| sentence.closed)
        .last()
        .or_else(|| within().last())
        .or(kept.first());
    match cut {
        Some(sentence) => &text[..sentence.end],
        None => text
            .char_indices()
            .nth(max_chars)
            .map_or(text, |(index, _)| &text[..index]),
    }
}

/// 一段台词写失控时只留开头的几句整话。
///
/// 真实 LLM 写结构化输出时，最后一个字符串字段偶尔收不住：话说完了还一句接一句地加结束语
/// （“就这样。散会。再见。完毕。……”），拖到几百上千字，甚至写满输出上限。超过 `runaway_chars`
/// 的段落按失控处理，只留开头 `kept_chars` 以内的整句；没超过的原样不动。
fn rein_in(text: String, runaway_chars: usize, kept_chars: usize) -> String {
    if text.chars().count() <= runaway_chars {
        return text;
    }
    leading_sentences(before_sign_off(&text), kept_chars).to_owned()
}

/// 落款之前的部分。句末标点后面紧跟着破折号（“……我只认读数。——Dr. Chen”）算落款：
/// 失控的段落常常是在这里把话说完、署了名，然后又接着往下写。没有落款就是全文。
fn before_sign_off(text: &str) -> &str {
    let mut sentence_just_ended = false;
    for (index, c) in text.char_indices() {
        if c == '—' && sentence_just_ended {
            return text[..index].trim_end();
        }
        sentence_just_ended = is_sentence_end(c)
            || (sentence_just_ended && (is_closing_mark(c) || c.is_whitespace()));
    }
    text
}

/// 科学家段落的长度把关：随口一说和内部邮件各有各的上限。
///
/// 哪种写法是 Code 定的（`scientist_mode`），所以由引擎带着 `open_conflict` 来调，不放进
/// [`Draft::normalize`]。
/// 右屏上评论和两条头条排在一起。剧本的评论自带“热评｜@网名：”，模型写的只是一句话：
/// 补上同样的“热评｜”标签，模型偶尔自己加的“读者评论：”之类的前缀先去掉。
pub fn comment_line(comment: String) -> String {
    let mut text = comment.trim();
    for label in COMMENT_LABELS {
        if let Some(rest) = text.strip_prefix(label) {
            text = rest.trim_start();
            break;
        }
    }
    format!("热评｜{text}")
}

const COMMENT_LABELS: [&str; 6] = ["热评｜", "热评：", "热评:", "读者评论：", "读者评论:", "评论："];

pub fn rein_in_scientist(text: String, open_conflict: bool) -> String {
    if open_conflict {
        rein_in(text, EMAIL_RUNAWAY_CHARS, EMAIL_KEPT_CHARS)
    } else {
        rein_in(text, REMARK_RUNAWAY_CHARS, REMARK_KEPT_CHARS)
    }
}

/// 散文字段的通用整理：去掉看不见的字符和文末夹带的 JSON 收尾符号，半角标点换成全角。
fn tidy_prose(text: String) -> String {
    fullwidth_punctuation(strip_json_tail(strip_invisible(text)))
}

/// 去掉散文末尾夹带的 JSON 收尾符号。
///
/// 真实 LLM 偶尔把结构化输出的收尾（`”}}`）写进最后一个字符串里。只在文本以 `}` 结尾时动手：
/// 去掉这串 `}`，以及紧挨着它、在文中找不到左引号配对的那个右引号。
fn strip_json_tail(text: String) -> String {
    let trimmed = text.trim_end();
    if !trimmed.ends_with('}') {
        return text;
    }
    let body = trimmed.trim_end_matches(['}', ' ']);
    let unpaired_curly = |rest: &str| rest.matches('“').count() <= rest.matches('”').count();
    let unpaired_straight = |rest: &str| rest.matches('"').count() % 2 == 0;
    let body = match (body.strip_suffix('”'), body.strip_suffix('"')) {
        (Some(rest), _) if unpaired_curly(rest) => rest,
        (_, Some(rest)) if unpaired_straight(rest) => rest,
        _ => body,
    };
    body.trim_end().to_owned()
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

/// 回合剧场：两条头条、一条评论，按需附质询方开场白和科学家反馈。
///
/// 字段名是特意取的。Claude 的结构化输出按字段名的字典序写各段，量下来有两条规律：
/// - **最后一个字符串字段偶尔收不住**（每百回合两到五次）：话说完了还一句接一句地加结束语，
///   拖到几百上千字，甚至写满输出上限。排在前面的字段没出过这种事。
/// - **可写可不写的段落不能排在第一个**：开头就是一个空字符串时，后面该写的科学家段落有一半被写成空的。
///
/// 所以让必写的头条排第一、只有一句话的短评排最后，可写可不写的两段夹在中间：
/// `headlines_zh` < `inquiry_opening_zh` < `scientist_feedback_zh` < `sharp_comment_zh`。
/// 这样排之后一百多个回合里没有再出现收不住或写空；[`rein_in`] 的长度把关留着兜底。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TheatreDraft {
    pub headlines_zh: Vec<String>,
    /// 质询方的开场白；这一年没有质询时不写。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inquiry_opening_zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scientist_feedback_zh: Option<String>,
    /// 一句话的读者评论或专栏短评。
    pub sharp_comment_zh: String,
}

impl TheatreDraft {
    /// 结构化输出里“不用写”的段落是空字符串：一律当作没写。各段做通用整理（[`tidy_prose`]）；
    /// 短评和质询方开场白写失控时只留开头的几句（[`rein_in`]）。科学家段落的长度由引擎把关
    /// （[`rein_in_scientist`]）。
    fn normalized(mut self) -> Self {
        let tidy =
            |text: Option<String>| text.map(tidy_prose).filter(|text| !text.trim().is_empty());
        self.headlines_zh = self.headlines_zh.into_iter().map(tidy_prose).collect();
        self.sharp_comment_zh = rein_in(
            tidy_prose(self.sharp_comment_zh),
            COMMENT_RUNAWAY_CHARS,
            COMMENT_KEPT_CHARS,
        );
        self.scientist_feedback_zh = tidy(self.scientist_feedback_zh);
        self.inquiry_opening_zh = tidy(self.inquiry_opening_zh)
            .map(|text| rein_in(text, INQUISITOR_RUNAWAY_CHARS, INQUISITOR_KEPT_CHARS));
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
        require_zh_prose("sharp_comment_zh", &self.sharp_comment_zh)?;
        if let Some(feedback) = &self.scientist_feedback_zh {
            require_zh_prose("scientist_feedback_zh", feedback)?;
        }
        if let Some(opening) = &self.inquiry_opening_zh {
            require_zh_prose("inquiry_opening_zh", opening)?;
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
    fn normalize(mut self) -> Self {
        self.reply_zh = rein_in(
            tidy_prose(self.reply_zh),
            INQUISITOR_RUNAWAY_CHARS,
            INQUISITOR_KEPT_CHARS,
        );
        self
    }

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

/// 某个任务的回包，模块收不收：收下时为 `None`，不收时是原因。
///
/// 调用记录只知道“请求发出去了、回包到了”。回包到了却过不了上面的草稿校验时，模块按规则降级，
/// 调用记录本身看不出原因；编排器记账时用它把原因补上。
pub fn rejection(task: crate::ports::LlmTask, json: &str) -> Option<AiError> {
    use crate::ports::LlmTask;
    let outcome = match task {
        LlmTask::BriefStatement => parse::<StatementBriefDraft>(json).map(|_| ()),
        LlmTask::TurnTheatre => parse::<TheatreDraft>(json).map(|_| ()),
        LlmTask::BriefDefense => parse::<DefenseBriefDraft>(json).map(|_| ()),
        LlmTask::HearingReply => parse::<HearingReplyDraft>(json).map(|_| ()),
    };
    outcome.err()
}
