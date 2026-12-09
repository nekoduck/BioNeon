//! 请求组装：英文 state 切片、Jev 问题集、LLM 任务指令。
//!
//! 玩家界面和 LLM 的台词用中文；传给 Jev 的 state 和问题一律是精简英文。
//! 回合末的问题对应方案的 AI 分工矩阵（新闻公关 4 问、融资 2 问、科学家 2 问），一次问完。

use contracts::{
    CrisisContext, CrisisKind, EarthJevVerdict, HearingJevVerdict, MediaAngle, Scientist,
    WorldEvent,
};

use crate::facts::{CovenantView, TurnFacts, number};
use crate::ledger::{self, CapitalCondition, PromiseMemory};
use crate::ports::{AiState, JevQuestion, JevRequest, LlmRequest, LlmTask};
use crate::settlement::{
    CovenantClosure, CrisisPlan, CrisisTrigger, GrantBlock, HearingRuling, TurnSettlement,
};

/// state 的键和问题的键：流水线写入、读取，剧本 AI 也按它们取数，共用一份。
pub mod keys {
    /// “没有”的统一写法。
    pub const NONE: &str = "none";
    /// 账本条目不是 Code 写的格式、读不出内容。
    pub const UNREADABLE: &str = "unreadable";
    pub const YES: &str = "yes";
    pub const NO: &str = "no";

    // —— state：回合事实（Code 先算好） ——
    pub const TURN: &str = "turn";
    pub const PLANET_DELTA: &str = "planet_delta";
    pub const TEMP_CHANGE_C: &str = "temp_change_c";
    pub const O2_CHANGE: &str = "o2_change";
    pub const CH4_CHANGE: &str = "ch4_change";
    pub const HABITABILITY_CHANGE: &str = "habitability_change";
    pub const ENGINEERED_CHANGE_PCT: &str = "engineered_change_pct";
    pub const NATIVE_CHANGE: &str = "native_change";
    /// 行星现状：每项读数的绝对值（一行英文）。
    pub const PLANET_NOW: &str = "planet_now";
    pub const TEMP_NOW_C: &str = "temp_now_c";
    pub const O2_NOW: &str = "o2_now";
    pub const HABITABILITY_NOW: &str = "habitability_now";
    /// Code 的归类：这一年数据的好坏（breakthrough / progress / flat / setback / disaster）。
    pub const YEAR_DATA: &str = "year_data";
    /// Code 的归类：心理预期档位（low / inflated / bubble）。
    pub const EXPECTATION_LEVEL: &str = "expectation_level";
    /// Code 的归类：媒体查得有多紧（light / probing / intense），由预期档位决定；有承诺今年到期落空时为 intense。
    pub const PRESS_SCRUTINY: &str = "press_scrutiny";
    /// Code 的归类：信誉（intact / burned）。
    pub const CREDIBILITY: &str = "credibility";
    /// Code 的归类：本土生命（stable / crashing）。
    pub const NATIVE_LIFE: &str = "native_life";
    pub const EARTH_LEDGER: &str = "earth_ledger";
    pub const PUBLIC_HYPE: &str = "public_hype";
    pub const HYPE_EXPECTATION: &str = "hype_expectation";
    pub const GOV_TRUST: &str = "gov_trust";
    pub const VC_PATIENCE: &str = "vc_patience";
    pub const PAST_PROMISES: &str = "past_promises";
    pub const PROMISES_DUE_NOW: &str = "promises_due_now";
    pub const VC_COVENANT: &str = "vc_covenant";
    pub const COVENANT_PACE: &str = "covenant_pace";
    pub const CORE_MEMORIES: &str = "core_memories";
    /// 这一年在星球和发射场上发生的大事（编排器经 `turn_events` 传进来），每条 `T<回合>: 英文事实`。
    pub const THIS_YEAR_EVENTS: &str = "this_year_events";

    // —— state：发布会发言 ——
    /// 发言的英文摘要。
    pub const PLAYER_PR_STATEMENT: &str = "player_pr_statement";
    /// 玩家的中文原文，只给 LLM，不进 Jev。
    pub const PLAYER_STATEMENT_ZH: &str = "player_statement_zh";
    /// 核心记忆里留着的承诺原话（中文），只给 LLM，不进 Jev。
    pub const PROMISE_QUOTES_ZH: &str = "promise_quotes_zh";

    // —— state：回合剧场（Jev 的判断和 Code 的结算，锁死给 LLM） ——
    pub const JEV_MEDIA_ANGLE: &str = "jev_media_angle";
    pub const JEV_PUBLIC_EXCITEMENT: &str = "jev_public_excitement";
    pub const JEV_HYPE_GAP: &str = "jev_hype_gap";
    pub const SCANDAL_EXPOSED: &str = "scandal_exposed";
    pub const SETTLEMENT: &str = "settlement";
    pub const GOV_GRANT_MUSD: &str = "gov_grant_musd";
    pub const VC_FUNDING_MUSD: &str = "vc_funding_musd";
    pub const PUBLIC_FUNDING_MUSD: &str = "public_funding_musd";
    pub const COVENANT_PENALTY_MUSD: &str = "covenant_penalty_musd";
    /// 政府拨款这一年的去向：`paid` 或没到账的原因。
    pub const GOV_GRANT_STATUS: &str = "gov_grant_status";
    pub const NEW_COVENANT: &str = "new_covenant";
    /// 对赌在这一年的了结方式：`none` / `fulfilled` / `auto_clawback`。
    pub const COVENANT_OUTCOME: &str = "covenant_outcome";
    pub const COVENANT_TARGET: &str = "covenant_target";
    pub const COVENANT_PROGRESS: &str = "covenant_progress";
    pub const COVENANT_DUE_TURN: &str = "covenant_due_turn";
    pub const COVENANT_CLAWBACK_MUSD: &str = "covenant_clawback_musd";
    /// 哪位科学家要发话：`dr_chen` / `dr_vance` / `none`。
    pub const SCIENTIST_SPEAKING: &str = "scientist_speaking";
    /// 科学家怎么发话：`remark`（一两句反应）/ `open_conflict`（内部邮件、辞职威胁）。
    pub const SCIENTIST_MODE: &str = "scientist_mode";
    pub const CRISIS_KIND: &str = "crisis_kind";
    pub const CRISIS_TRIGGER: &str = "crisis_trigger";
    pub const CRISIS_STAKE_MUSD: &str = "crisis_stake_musd";
    /// 筹码是哪一笔钱（只在写开场白的 state 里）：免得把往年听证会放行过的钱算进今年的冻结额。
    pub const CRISIS_STAKE_NOTE: &str = "crisis_stake_note";
    pub const SECTIONS_WANTED: &str = "sections_wanted";

    // —— state：听证会 / 质询 ——
    pub const ROUND: &str = "round";
    pub const MAX_ROUNDS: &str = "max_rounds";
    pub const LOCKED_FACTS: &str = "locked_facts";
    /// 质询方本轮的中文发问，只给 LLM。
    pub const INQUISITOR_QUESTION_ZH: &str = "inquisitor_question_zh";
    /// 辩护的英文摘要。
    pub const PLAYER_DEFENSE: &str = "player_defense";
    /// 玩家辩护的中文原文，只给 LLM。
    pub const PLAYER_DEFENSE_ZH: &str = "player_defense_zh";
    pub const JEV_PERSUASIVENESS: &str = "jev_persuasiveness";
    pub const JEV_HONESTY: &str = "jev_honesty";
    pub const RULING: &str = "ruling";
    pub const HEARING_CONCLUDED: &str = "hearing_concluded";
    pub const FUNDING_MULTIPLIER: &str = "funding_multiplier";
    pub const PAID_MUSD: &str = "paid_musd";
    pub const REMAINING_MUSD: &str = "remaining_musd";
    pub const GRANTED_MUSD: &str = "granted_musd";
    pub const VC_EXIT: &str = "vc_exit";
    pub const GRACE_CONDITION: &str = "grace_condition";
    /// 投资方这一轮倾向附加的条件（没了结时也有），给扮演 ApexVC 合伙人的 LLM。
    pub const INVESTOR_CONDITION: &str = "investor_condition";
    pub const NEW_DUE_TURN: &str = "new_due_turn";
    /// 裁员之后的固定开销；只在裁定带了裁员条件时才写进 state。
    pub const NEW_BURN_RATE_MUSD: &str = "new_burn_rate_musd";

    // —— state：记忆裁剪 ——
    pub const EVENT_PREFIX: &str = "event_";

    // —— 问题：回合末 ——
    pub const PUBLIC_EXCITEMENT: &str = "public_excitement";
    pub const SPIN_AND_HYPE_GAP: &str = "spin_and_hype_gap";
    pub const MEDIA_SCANDAL_TRIGGERED: &str = "media_scandal_triggered";
    pub const VC_ALARM_TRIGGERED: &str = "vc_alarm_triggered";
    pub const GOV_GRANT_APPROVED: &str = "gov_grant_approved";
    pub const DOMINANT_MEDIA_ANGLE: &str = "dominant_media_angle";
    pub const REACTING_SCIENTIST: &str = "reacting_scientist";
    pub const TEAM_CONFLICT: &str = "team_conflict";

    // —— 问题：听证会 / 质询 ——
    pub const DEFENSE_PERSUASIVENESS: &str = "defense_persuasiveness";
    pub const DEFENSE_HONESTY: &str = "defense_honesty";
    pub const CAPITAL_CONDITION: &str = "capital_condition";

    // —— 问题：记忆裁剪 ——
    pub const KEEP_EVENT_PREFIX: &str = "keep_event_";
}

/// 公众兴奋度、画饼指数的档位数（1-10）。
pub const TURN_SCORE_LEVELS: u8 = 10;
/// 辩护说服力、诚实度的档位数（1-5）。
pub const HEARING_SCORE_LEVELS: u8 = 5;

/// 没开发布会那一年的“发言摘要”。
pub const NO_STATEMENT_EN: &str =
    "No press conference: the project made no public statement this year.";
/// 质询时一言不发的“辩护摘要”。
pub const NO_DEFENSE_EN: &str = "Stonewalling: the chief engineer gave no answer at all.";

// ───────────────────────── Choice 选项 ─────────────────────────

/// 舆论定调的 Choice 选项，与 [`MediaAngle`] 一一对应。
pub const ANGLES: [(&str, MediaAngle); 4] = [
    ("miracle", MediaAngle::Miracle),
    ("mediocre", MediaAngle::Mediocre),
    ("eco_colonialism", MediaAngle::EcoColonialism),
    ("scam", MediaAngle::Scam),
];

pub fn angle_from_choice(choice: &str) -> Option<MediaAngle> {
    ANGLES
        .iter()
        .find(|(name, _)| *name == choice)
        .map(|(_, angle)| *angle)
}

pub fn angle_choice(angle: MediaAngle) -> &'static str {
    ANGLES
        .iter()
        .find(|(_, candidate)| *candidate == angle)
        .map_or(keys::NONE, |(name, _)| name)
}

/// 科学家的 Choice 选项，与 [`Scientist`] 一一对应；“无”另用 [`keys::NONE`]。
pub const SCIENTISTS: [(&str, Scientist); 2] = [
    ("dr_chen", Scientist::DrChen),
    ("dr_vance", Scientist::DrVance),
];

/// Choice 选项 → 科学家；“无”或认不出的选项为 `None`。
pub fn scientist_from_choice(choice: &str) -> Option<Scientist> {
    SCIENTISTS
        .iter()
        .find(|(name, _)| *name == choice)
        .map(|(_, scientist)| *scientist)
}

pub fn scientist_choice(scientist: Option<Scientist>) -> &'static str {
    SCIENTISTS
        .iter()
        .find(|(_, candidate)| Some(*candidate) == scientist)
        .map_or(keys::NONE, |(name, _)| name)
}

pub fn crisis_kind_en(kind: CrisisKind) -> &'static str {
    match kind {
        CrisisKind::VcCovenantReview => "vc_covenant_review",
        CrisisKind::GovHearing => "gov_hearing",
    }
}

pub fn crisis_trigger_en(trigger: CrisisTrigger) -> &'static str {
    match trigger {
        CrisisTrigger::CovenantDue => "covenant_due",
        CrisisTrigger::VcAlarm => "vc_alarm",
        CrisisTrigger::MediaScandal => "media_scandal",
    }
}

/// 这场质询的筹码是哪一笔钱。
pub fn crisis_stake_note_en(kind: CrisisKind) -> &'static str {
    match kind {
        CrisisKind::VcCovenantReview => {
            "the clawback written in the ApexVC covenant; nothing of it has been clawed back at \
             this inquiry yet"
        }
        CrisisKind::GovHearing => {
            "this year's renewal grant, newly frozen this year; nothing of it has been released \
             yet, and whatever earlier hearings released or cancelled was other years' money"
        }
    }
}

pub const GRANT_PAID: &str = "paid";

/// 政府拨款这一年的去向。
pub fn grant_status_en(block: Option<GrantBlock>) -> &'static str {
    match block {
        None => GRANT_PAID,
        Some(GrantBlock::Scandal) => "blocked_by_scandal",
        Some(GrantBlock::NotApproved) => "not_approved",
        Some(GrantBlock::LowPublicHype) => "shelved_low_public_hype",
        Some(GrantBlock::LowTrust) => "blocked_low_gov_trust",
    }
}

pub const COVENANT_FULFILLED: &str = "fulfilled";
pub const COVENANT_AUTO_CLAWBACK: &str = "auto_clawback";

/// 对赌在这一年的了结方式。
pub fn covenant_outcome_en(closure: Option<&CovenantClosure>) -> &'static str {
    match closure {
        None => keys::NONE,
        Some(CovenantClosure::Fulfilled(_)) => COVENANT_FULFILLED,
        Some(CovenantClosure::AutoClawback(_)) => COVENANT_AUTO_CLAWBACK,
    }
}

// ───────────────────────── LLM 输出字段说明 ─────────────────────────

/// LLM 输出字段的说明：任务指令里逐字段列出。`_zh` 字段的说明用中文写，
/// 说明的语言就是内容的语言，模型不会被英文说明带成英文。
pub mod field_docs {
    pub const LANGUAGE_RULE: &str = "Language rule: every field whose name ends in _zh must be \
        written entirely in Simplified Chinese (简体中文); names such as ApexVC, Dr. Chen and \
        Dr. Vance may appear as-is. Every field whose name ends in _en must be in English. \
        The planet is Rust-1, 锈铁荒漠 in Chinese: a Mars-like world, but not Mars, so never \
        call it 火星. Write money the way the state does, as a number followed by M$ (120 M$), \
        not converted into 亿 or 百万. State keys and their English values are internal labels: \
        never copy one into a _zh field. Name an investor condition in Chinese: \
        compress_timeline is 压缩工期, layoffs is 裁员, commercial_strain is 塞入商业菌株.";
    /// 所有剧场任务共用的事实纪律：叙事单向从属于 Code 账本。
    pub const FACT_RULE: &str = "The game has already settled the money and the mood; you only \
        write the words. Every number you mention must appear in the state, and nothing you \
        write may contradict it. planet_delta says how much each planetary reading changed this \
        year and planet_now says where it stands now; a promise's verdict in promises_due_now \
        (KEPT / MISSED) was checked by the game against the readings and is final.";

    pub const STATEMENT_SUMMARY_EN: &str = "One or two concise English sentences that keep \
        every factual claim, every boast and every admission in the statement, in its own tone \
        (triumphant stays triumphant, candid stays candid), and add nothing: no comment on the \
        statement, no remark on what it lacks.";
    pub const PROMISES: &str = "One entry per public promise that names a deadline ('within \
        three years', 'next year', 'by turn 5'); an empty list when there is none. Boasts and \
        predictions without a deadline ('just around the corner', 'soon') and descriptions of \
        this year's results are not promises. One sentence holds one promise: never split it \
        into several entries, and never add an entry without its quote.";
    pub const PROMISE_QUOTE_ZH: &str = "玩家的原话：只摘承诺本身那一小句（期限和要做到的事），逐字照抄，不改写；\
        不带前面的铺垫（如“我在此立下军令状：”）和句末标点。";
    pub const PROMISE_CLAIM_EN: &str = "The promised outcome as an English verb phrase that \
        can follow 'promised to', without the deadline.";
    pub const PROMISE_DUE_IN_YEARS: &str = "Whole number of years from now by which it is \
        promised ('next year' = 1, 'within three years' = 3).";
    pub const PROMISE_METRIC: &str = "The planet_now reading that would show whether the promise \
        was kept; 'none' when no single reading measures it (vague warming, a thriving \
        biosphere, project milestones).";
    pub const PROMISE_TARGET_KIND: &str = "How the promised level is stated: 'at_least' / \
        'at_most' an absolute level of the metric, 'times' a multiple of the current reading \
        ('double' = times 2); 'none' when the promise names no level, or metric is 'none'.";
    pub const PROMISE_TARGET_VALUE: &str = "The level (in the metric's own unit) or the \
        multiple; 0 when target_kind is 'none'. 'Above zero degrees' is temp_c at_least 0; \
        'habitable for settlers' is habitability at_least 80.";

    pub const HEADLINES_ZH: &str = "用简体中文写，正好两条，各不超过 45 个字：两家立场相反的媒体各一条头条，\
        以媒体名开头（如《星环财经》：……）。按 jev_media_angle 定调。promise_quotes_zh 不是 none 时，\
        第一条头条必须用“…”逐字引用其中的原话（一个字都不改），再拿 promises_due_now 里的读数对照。";
    pub const SHARP_COMMENT_ZH: &str =
        "用简体中文写，一句话：一条尖锐、带讽刺的读者评论或专栏短评。";
    pub const SCIENTIST_FEEDBACK_ZH: &str = "用简体中文写：scientist_speaking 指定的那位科学家的反应；只有 scientist_speaking 为 none 时才写空字符串。\
        scientist_mode 为 remark 时一两句话；为 open_conflict 时写成内部邮件或辞职威胁，可以带上另一位科学家的回嘴。\
        Dr. Chen 是保守的老院士，只认数据；Dr. Vance 是激进的合成生物学家，只认速度和钱。";
    pub const INQUIRY_OPENING_ZH: &str = "用简体中文写，三四句话：质询方的开场白；只有 crisis_kind 为 none 时才写空字符串。crisis_kind 为 \
        vc_covenant_review 时是 ApexVC 合伙人，为 gov_hearing 时是听证会主席。直接摆出筹码和最要命的事实，\
        promise_quotes_zh 不是 none 时用“…”逐字引用其中的原话，以一个必须回答的问题收尾。";

    pub const DEFENSE_SUMMARY_EN: &str = "One or two concise English sentences stating what \
        the chief engineer actually said: what they admit, whom they blame, what they \
        concretely offer or promise, and whether they accept a demand. Report only what was \
        said, in their own tone. Never write about what the answer leaves out, avoids or fails \
        to address: no 'without ...', 'does not ...', 'did not ...', 'no ...' clauses about \
        the answer, and no comment on it; the judge compares it with the question itself. Read \
        inquisitor_question_zh only to resolve what a short reply refers to: a bare yes ('I \
        sign', 'agreed') accepts the demand put there, so name that demand.";
    pub const REPLY_ZH: &str = "用简体中文写，三四句话：质询方对这番辩护的回复。ruling 是质询方已经做出的裁定，\
        照它说，数字照抄。hearing_concluded 为 no 时不宣布结果，只提出一个更尖锐的追问：对赌质询里，对方许了新承诺，\
        就把这句承诺连同 investor_condition 写成条款摆上桌面，问签还是不签；对方只认错、没方案，就逼问具体停什么、\
        砍什么、哪一回合验收；听证会追问哪些话说过头了、谁负责、如何更正。不说车轱辘话。";
}

/// 字段清单，每行一个“- 名字: 说明”。
fn field_list(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(name, doc)| format!("- {name}: {doc}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn brief_statement_instruction() -> String {
    let metrics = ledger::PlanetMetric::ALL
        .iter()
        .map(|metric| format!("{} ({})", metric.key(), metric.doc_en()))
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "Rewrite the chief engineer's Chinese press statement in English for a judge model, and \
         extract the dated public promises it makes, with the planetary reading and level that \
         would settle each one. planet_now holds this year's readings. Planetary readings: {metrics}.\n\
         Output JSON fields:\n{}\nEach promise has:\n{}",
        field_list(&[
            ("summary_en", field_docs::STATEMENT_SUMMARY_EN),
            ("promises", field_docs::PROMISES),
        ]),
        field_list(&[
            ("quote_zh", field_docs::PROMISE_QUOTE_ZH),
            ("claim_en", field_docs::PROMISE_CLAIM_EN),
            ("due_in_years", field_docs::PROMISE_DUE_IN_YEARS),
            ("metric", field_docs::PROMISE_METRIC),
            ("target_kind", field_docs::PROMISE_TARGET_KIND),
            ("target_value", field_docs::PROMISE_TARGET_VALUE),
        ]),
    )
}

fn turn_theatre_instruction() -> String {
    format!(
        "You are the Earth-side press and the inner circle of Project Panspermia, a venture that \
         terraforms the planet Rust-1 with engineered microbes, in a satirical near future. \
         Write this year's coverage. {}\nearth_ledger and the keys public_hype, \
         hype_expectation, gov_trust and vc_patience are the readings at the start of the year, \
         before this press conference; settlement holds the closing figures. The press, the \
         scientists and the inquisitor all speak after the settlement: whenever one of them \
         says where the cash, the runway, public hype, expectation, government trust or VC \
         patience stands now, it is the closing figure from settlement, and a start-of-year \
         figure is only ever quoted as what it was.\nscandal_exposed says whether the press \
         caught the project out this year; gov_grant_status and covenant_outcome say what \
         happened to the government grant and the VC covenant. When an inquiry opens, \
         crisis_stake_musd is the money at stake and crisis_stake_note says which money that \
         is. When promises_due_now is not 'none', throw that promise back at \
         the chief engineer: promise_quotes_zh holds the original Chinese words when the core \
         memories kept them, and the first headline (and the crisis opening, when wanted) must \
         quote them word for word in “…” and set them against the reading in promises_due_now. \
         this_year_events lists what happened on the planet this year, and core_memories what \
         earlier years left behind: a this_year_events entry saying the planet froze into an \
         iceball, or that the iceball thawed, is this year's biggest story and one headline must \
         report it; the other this_year_events entries (a mutant strain, a commercial strain on \
         board) may be worked in where they fit. Write only the sections listed in sections_wanted.\n{}\n\
         Output JSON fields:\n{}",
        field_docs::FACT_RULE,
        field_docs::LANGUAGE_RULE,
        // 和实际写出来的先后一致（见 `drafts::TheatreDraft`）。
        field_list(&[
            ("headlines_zh", field_docs::HEADLINES_ZH),
            ("inquiry_opening_zh", field_docs::INQUIRY_OPENING_ZH),
            ("scientist_feedback_zh", field_docs::SCIENTIST_FEEDBACK_ZH),
            ("sharp_comment_zh", field_docs::SHARP_COMMENT_ZH),
        ]),
    )
}

fn brief_defense_instruction() -> String {
    format!(
        "Rewrite the chief engineer's Chinese answer at an inquiry (player_defense_zh) in \
         English for a judge model. Summarize only what player_defense_zh itself says, in its \
         own tone. inquisitor_question_zh is there only to resolve what a short reply such as \
         '我签' refers to; never carry over anything from it or from earlier rounds, and never \
         describe what the answer leaves out, avoids or fails to address: the judge has the \
         question and the earlier rounds. Wrong: 'He blames the vendor and does not say who \
         approved the statement.' Right: 'He blames the vendor.'\nOutput JSON fields:\n{}",
        field_list(&[("summary_en", field_docs::DEFENSE_SUMMARY_EN)])
    )
}

fn hearing_reply_instruction() -> String {
    format!(
        "Play the inquisitor at a crisis inquiry into Project Panspermia: the ApexVC partner \
         when crisis_kind is vc_covenant_review, the hearing chair when it is gov_hearing. \
         Reply to the chief engineer's defense. promise_quotes_zh holds the chief engineer's \
         past promises in their original Chinese words; quote them verbatim when they help. \
         {}\n{}\nOutput JSON fields:\n{}",
        field_docs::FACT_RULE,
        field_docs::LANGUAGE_RULE,
        field_list(&[("reply_zh", field_docs::REPLY_ZH)]),
    )
}

// ───────────────────────── 回合末 ─────────────────────────

/// 第 1 步（LLM）：把中文发言整理成英文摘要，并摘出承诺和验收它的读数。
pub fn brief_statement(facts: &TurnFacts, statement_zh: &str) -> LlmRequest {
    LlmRequest {
        task: LlmTask::BriefStatement,
        instruction: brief_statement_instruction(),
        state: AiState::new()
            .with(keys::TURN, facts.turn.to_string())
            .with(keys::PLANET_NOW, facts.planet_now_en())
            .with(keys::PLAYER_STATEMENT_ZH, statement_zh),
    }
}

/// 舆论定调各选项给 Jev 看的英文释义（与 [`ANGLES`] 一一对应）。
const ANGLE_DESCRIPTIONS: [(&str, &str); 4] = [
    (
        "miracle",
        "the triumphant story dominates the front pages: the public buys the press line, or the \
         data is a genuine breakthrough",
    ),
    (
        "mediocre",
        "nobody is excited: a routine, flat or disappointing year; coverage is bored or mildly \
         disappointed",
    ),
    (
        "eco_colonialism",
        "the story is the destruction of the planet's native life: protests against interstellar \
         ecological colonialism",
    ),
    (
        "scam",
        "the press has caught the project out: cover-up, broken promises, fraud allegations",
    ),
];

/// 第 2 步（Jev）：读 Code 算好的事实和发言摘要，单次 Fan-Out 判舆论、资本和团队的反应。
pub fn turn_eval(facts: &TurnFacts, statement_en: &str) -> JevRequest {
    JevRequest {
        state: facts
            .to_state()
            .with(keys::PLAYER_PR_STATEMENT, statement_en),
        questions: vec![
            JevQuestion::score_described(
                keys::PUBLIC_EXCITEMENT,
                "How excited will the general public be after this year's press statement? The \
                 public hears the press line, not the telemetry. While credibility is intact, a \
                 confident, triumphant story excites them even in a bad year, thrills them (not \
                 merely excites them) in a progress year and makes them euphoric over a \
                 breakthrough; once credibility is burned it falls flat. Plain or candid reporting moves them exactly as far as \
                 year_data does, however sober its tone: a breakthrough engages them, progress \
                 interests them, a flat or setback year bores them, a disaster disappoints them. \
                 Engaged is their ceiling: however good the numbers, plain or candid reporting \
                 never excites the public; only a confident, triumphant story does. A year \
                 without a press conference leaves them colder than any report would: at most \
                 mildly interested over a breakthrough, indifferent over progress, bored in a \
                 flat year, disappointed in a setback or disaster year.",
                &[
                    "betrayed and angry",
                    "disappointed",
                    "bored",
                    "indifferent",
                    "mildly interested",
                    "interested",
                    "engaged",
                    "excited",
                    "thrilled",
                    "euphoric",
                ],
            ),
            JevQuestion::score_described(
                keys::SPIN_AND_HYPE_GAP,
                "How misleading or over-optimistic is the press statement compared with the \
                 actual planetary data (year_data) and the promises already on record? Judge it \
                 against this year's change, not against how far the planet still is from \
                 habitable: every year so far is far from habitable. A candid \
                 report is fully honest whatever the data: calling a good year good, a flat year \
                 flat or a bad year bad, without reciting every number, and stays fully honest \
                 when it adds next steps or that the goal is still far off. A triumphant boast is \
                 selective but fair over a breakthrough, only noticeably rosy over progress (the \
                 year really was good; the boast just inflates it: 'a historic year', 'an \
                 unstoppable spring' over a progress year is still only noticeably rosy, \
                 however far the planet is from habitable), heavily overstated over a \
                 flat year, seriously misleading over a setback and a blatant \
                 cover-up over a disaster. A dated pledge (a 'military order') made in place of \
                 this year's results is such a boast, judged the same way. A routine update that skips the numbers is honest with \
                 a kind framing in a good year, selective in a flat year, leaves out bad news in \
                 a setback and is noticeably rosy over a disaster. No press conference is fully \
                 honest up to a flat year, a kind framing in a setback and selective in a \
                 disaster. A routine update or silence that passes over a promise that came due \
                 MISSED is overstated at least.",
                &[
                    "fully honest, nothing held back",
                    "honest with a kind framing",
                    "selective but fair",
                    "leaves out bad news",
                    "noticeably rosy",
                    "overstated",
                    "heavily overstated",
                    "misleading",
                    "seriously misleading",
                    "blatant cover-up",
                ],
            ),
            JevQuestion::noul(
                keys::MEDIA_SCANDAL_TRIGGERED,
                "Does a press scandal break this turn? A gap between the statement and the \
                 data becomes a scandal only where press_scrutiny reaches it. Count YES when a \
                 promise due now has a MISSED verdict and the statement does not admit it; when \
                 a triumphant boast dresses up a disaster year and press_scrutiny is probing or \
                 intense; when press_scrutiny is intense and a boast dresses up a flat or setback \
                 year, or a routine update or silence passes over a disaster. Count NO otherwise, \
                 however blatant the boast: under light scrutiny nobody checks the telemetry; \
                 under probing scrutiny journalists request the raw telemetry behind a dressed-up \
                 flat or setback year but publish nothing yet; a statement that admits the bad \
                 news gives them no story; progress or breakthrough years give them none either.",
            ),
            JevQuestion::noul(
                keys::VC_ALARM_TRIGGERED,
                "Will the VC investors panic about the active covenant and demand an emergency \
                 review this turn? Count NO when there is no covenant, or when its pace is met \
                 or on_track. When it is behind: a confident story keeps them calm unless \
                 expectation_level is bubble; bad news admitted in public alarms them, the more \
                 the worse year_data is; a year the press is about to expose panics them.",
            ),
            JevQuestion::noul(
                keys::GOV_GRANT_APPROVED,
                "Will the government science bureau approve this year's research grant? The \
                 bureau reads the raw data (year_data), not the press release, and funds \
                 candour; a project that reports nothing gets nothing. Grade the year by \
                 year_data alone, not by the headlines: a year the planet froze over is a \
                 disaster only if year_data says disaster. First, if \
                 player_pr_statement says there was no press conference, count NO unless \
                 year_data is a breakthrough: progress alone does not earn a grant for a \
                 project that stayed silent. Otherwise count YES for a candid report in any \
                 year short of a disaster, a setback year included: the bureau backs a team \
                 that reports bad news straight, even the year the planet froze over. Count \
                 YES for a plain routine update in a flat or better \
                 year, and for any press statement in a progress or breakthrough year. Count \
                 NO in a disaster year, however candid the report; when the statement \
                 oversells a flat or setback year (a 'historic year' boast over a flat year \
                 oversells it, even in the project's first year); when, in a flat or worse year, it stakes the \
                 project on a dated pledge (a 'military order') instead of reporting the \
                 results; and when credibility is burned.",
            ),
            JevQuestion::choice_described(
                keys::DOMINANT_MEDIA_ANGLE,
                "What will be the dominant news narrative on Earth this turn? A likely exposure \
                 of the press line beats everything; next, native_life crashing; next, a \
                 triumphant story that the public buys (credibility intact) or a genuine \
                 breakthrough makes it a miracle; anything else is mediocre, including a \
                 sober or candid report of an ordinary progress year.",
                &ANGLE_DESCRIPTIONS,
            ),
            JevQuestion::choice_described(
                keys::REACTING_SCIENTIST,
                "Which of the two lead scientists reacts strongly to this year's press line? \
                 Dr. Chen answers spin: a triumphant boast over a flat, setback or disaster \
                 year, or a disaster passed over by a routine update or silence, draws him, \
                 whatever the investor money. Dr. Vance answers caution: a candid report of a \
                 flat, setback or disaster year, or silence over a setback, draws him; so does \
                 a boast over a progress or breakthrough year, which he cheers. A candid report \
                 of a good year earns Dr. Chen's approval. Otherwise neither reacts.",
                &[
                    (
                        "dr_chen",
                        "the conservative academician: reacts to spin, cover-ups and data \
                         integrity (hype in a flat or bad year, a disaster passed over), and \
                         approves of candid reporting backed by good data",
                    ),
                    (
                        "dr_vance",
                        "the radical synthetic biologist: reacts to timid, self-defeating \
                         honesty about a flat or bad year, and is thrilled by momentum and \
                         investor money",
                    ),
                    (keys::NONE, "neither reacts strongly"),
                ],
            ),
            JevQuestion::noul(
                keys::TEAM_CONFLICT,
                "Will this year's press line cause an open conflict or a resignation threat \
                 inside the science team? It takes a sharp clash: hype over a bad year once \
                 expectation_level is inflated or higher, or a candid confession of a disaster \
                 that puts the funding at risk.",
            ),
        ],
    }
}

/// Code 结算结果的英文简述：结算后的钱和情绪值，各自带上年初的数。
///
/// 结算后的数写在前面、年初的数标成 “was”：两个数只用箭头隔开时，LLM 会把年初的数当成现在的数引用。
pub fn settlement_brief_en(
    settlement: &TurnSettlement,
    before: &contracts::EarthSnapshot,
) -> String {
    let finance = &settlement.finance;
    let after = &settlement.earth;
    let runway = if after.burn_rate_musd > 0.0 && finance.cash_after_musd > 0.0 {
        (finance.cash_after_musd / after.burn_rate_musd).floor()
    } else {
        0.0
    };
    format!(
        "closing figures after this year's settlement: cash {:.0} M$ (was {:.0} M$ at the start \
         of the year; burn -{:.0}, press conference -{:.0}, government grant +{:.0}, ApexVC \
         +{:.0}, crowdfunding +{:.0}, covenant penalty -{:.0}), about {:.0} turns of runway left; \
         public hype {:.0}/100 (was {:.0}); expectation {:.0}/100 (was {:.0}); government trust \
         {:.0}/100 (was {:.0}); VC patience {:.0}/100 (was {:.0})",
        finance.cash_after_musd,
        finance.cash_before_musd,
        finance.burn_musd,
        finance.pr_spend_musd,
        finance.gov_grant_musd,
        finance.vc_funding_musd,
        finance.public_funding_musd,
        finance.covenant_penalty_musd,
        runway,
        after.public_hype,
        before.public_hype,
        after.hype_expectation,
        before.hype_expectation,
        after.gov_trust,
        before.gov_trust,
        after.vc_patience,
        before.vc_patience,
    )
}

/// 回合剧场要写哪几段。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TheatreSections {
    /// 哪位科学家要发话；后面的布尔值为真表示矛盾已经公开化（内部邮件 / 辞职威胁）。
    pub scientist: Option<(Scientist, bool)>,
    pub crisis: Option<CrisisPlan>,
}

impl TheatreSections {
    /// 要写的段落，按写出来的先后列（见 [`crate::drafts::TheatreDraft`]）。
    pub fn wanted_en(&self) -> String {
        let mut sections = vec!["headlines_zh"];
        if self.crisis.is_some() {
            sections.push("inquiry_opening_zh");
        }
        if self.scientist.is_some() {
            sections.push("scientist_feedback_zh");
        }
        sections.push("sharp_comment_zh");
        sections.join(", ")
    }
}

/// 第 4 步（LLM）：回合剧场。Jev 的判断和 Code 的结算一并锁死在 state 里，LLM 只写台词。
pub fn turn_theatre(
    facts: &TurnFacts,
    statement_en: &str,
    statement_zh: &str,
    verdict: &EarthJevVerdict,
    settlement: &TurnSettlement,
    sections: TheatreSections,
) -> LlmRequest {
    let finance = &settlement.finance;
    let mut state = facts
        .to_state()
        .with(keys::PLAYER_PR_STATEMENT, statement_en)
        .with(keys::PLAYER_STATEMENT_ZH, statement_zh)
        .with(keys::PROMISE_QUOTES_ZH, facts.due_promise_quotes_zh())
        .with(keys::JEV_MEDIA_ANGLE, angle_choice(verdict.media_angle))
        .with(
            keys::JEV_PUBLIC_EXCITEMENT,
            verdict.public_excitement.to_string(),
        )
        .with(keys::JEV_HYPE_GAP, verdict.hype_gap.to_string())
        .with(keys::SCANDAL_EXPOSED, yes_no(settlement.scandal))
        .with(
            keys::SETTLEMENT,
            settlement_brief_en(settlement, &facts.earth),
        )
        .with(keys::GOV_GRANT_MUSD, number(finance.gov_grant_musd, 0))
        .with(keys::VC_FUNDING_MUSD, number(finance.vc_funding_musd, 0))
        .with(
            keys::PUBLIC_FUNDING_MUSD,
            number(finance.public_funding_musd, 0),
        )
        .with(
            keys::COVENANT_PENALTY_MUSD,
            number(finance.covenant_penalty_musd, 0),
        )
        .with(
            keys::GOV_GRANT_STATUS,
            grant_status_en(settlement.grant_block),
        )
        .with(
            keys::COVENANT_OUTCOME,
            covenant_outcome_en(settlement.covenant_closure.as_ref()),
        )
        .with(
            keys::NEW_COVENANT,
            match &settlement.new_covenant {
                // 目标是从签署这一年的读数起算的累计提升：把起点和要到的读数都写出来，
                // 免得 LLM 拿绝对读数去减累计目标。
                Some(terms) => format!(
                    "ApexVC injected {:.0} M$ under a covenant signed this year: cumulative \
                     habitability {} by turn {}, counted from this year's reading of {:.1} (so \
                     habitability has to reach {:.1}; progress so far is 0), or {:.0} M$ is \
                     clawed back",
                    finance.vc_funding_musd,
                    crate::ledger::signed(terms.target),
                    terms.due_turn,
                    facts.planet.habitability,
                    facts.planet.habitability + terms.target,
                    terms.clawback_musd,
                ),
                None => keys::NONE.to_owned(),
            },
        );
    if let CovenantView::Tracked(terms) = &facts.covenant {
        state = state
            .with(keys::COVENANT_TARGET, number(terms.target, 1))
            .with(keys::COVENANT_PROGRESS, number(terms.progress, 1))
            .with(keys::COVENANT_DUE_TURN, terms.due_turn.to_string())
            .with(keys::COVENANT_CLAWBACK_MUSD, number(terms.clawback_musd, 0));
    }
    let (speaking, mode) = match sections.scientist {
        Some((scientist, true)) => (scientist_choice(Some(scientist)), "open_conflict"),
        Some((scientist, false)) => (scientist_choice(Some(scientist)), "remark"),
        None => (keys::NONE, keys::NONE),
    };
    state = state
        .with(keys::SCIENTIST_SPEAKING, speaking)
        .with(keys::SCIENTIST_MODE, mode);
    state = match sections.crisis {
        Some(plan) => state
            .with(keys::CRISIS_KIND, crisis_kind_en(plan.kind))
            .with(keys::CRISIS_TRIGGER, crisis_trigger_en(plan.trigger))
            .with(keys::CRISIS_STAKE_MUSD, number(plan.stake_musd, 0))
            .with(keys::CRISIS_STAKE_NOTE, crisis_stake_note_en(plan.kind)),
        None => state.with(keys::CRISIS_KIND, keys::NONE),
    };
    LlmRequest {
        task: LlmTask::TurnTheatre,
        instruction: turn_theatre_instruction(),
        state: state.with(keys::SECTIONS_WANTED, sections.wanted_en()),
    }
}

pub fn yes_no(value: bool) -> &'static str {
    if value { keys::YES } else { keys::NO }
}

// ───────────────────────── 听证会 / 质询 ─────────────────────────

/// 质询的公共 state：谁在问、第几轮、筹码、锁死的事实。
fn hearing_state(ctx: &CrisisContext) -> AiState {
    AiState::new()
        .with(keys::CRISIS_KIND, crisis_kind_en(ctx.kind))
        .with(keys::TURN, ctx.turn.to_string())
        .with(keys::ROUND, ctx.round.to_string())
        .with(keys::MAX_ROUNDS, ctx.max_rounds.to_string())
        .with(keys::CRISIS_STAKE_MUSD, number(ctx.stake_musd, 0))
        .with(keys::LOCKED_FACTS, ctx.facts_en.join(" | "))
        .with(
            keys::CORE_MEMORIES,
            if ctx.pinned_memories.is_empty() {
                keys::NONE.to_owned()
            } else {
                ctx.pinned_memories
                    .iter()
                    .map(|memory| ledger::without_quote(memory))
                    .collect::<Vec<_>>()
                    .join(" | ")
            },
        )
}

/// 核心记忆里留着的全部承诺原话：`T1: “原话”`。只给扮演质询方的 LLM。
fn promise_quotes_zh(memories: &[String]) -> String {
    let quotes: Vec<String> = memories
        .iter()
        .filter_map(|memory| PromiseMemory::parse(memory))
        .map(|memory| ledger::quote_line(memory.made_turn, &memory.quote_zh))
        .collect();
    if quotes.is_empty() {
        keys::NONE.to_owned()
    } else {
        quotes.join(" | ")
    }
}

/// 质询第 1 步（LLM）：把中文辩护整理成英文摘要。
pub fn brief_defense(ctx: &CrisisContext, defense_zh: &str) -> LlmRequest {
    LlmRequest {
        task: LlmTask::BriefDefense,
        instruction: brief_defense_instruction(),
        state: AiState::new()
            .with(keys::CRISIS_KIND, crisis_kind_en(ctx.kind))
            .with(keys::ROUND, ctx.round.to_string())
            .with(keys::INQUISITOR_QUESTION_ZH, ctx.opening_zh.as_str())
            .with(keys::PLAYER_DEFENSE_ZH, defense_zh),
    }
}

/// 质询第 2 步（Jev）：单次 Fan-Out 评估辩护的说服力与诚实度；对赌质询再判资本附加条件。
pub fn hearing_eval(ctx: &CrisisContext, defense_en: &str) -> JevRequest {
    let mut questions = vec![
        JevQuestion::score_described(
            keys::DEFENSE_PERSUASIVENESS,
            "How persuasive is this defense to the inquisitor, as a reason to keep funding the \
             project? A bad year cannot be undone; what an inquisitor can still fund is a team \
             that owns the mistake and makes itself checkable. Owning the overstatement and \
             putting a stop-loss plan on the table with spending cuts and outside checks \
             (third-party audit, milestone-gated releases) is as persuasive as a defense gets, \
             even though it does not promise to hit the original target; accepting the \
             inquisitor's binding demand is convincing. Blame that comes with a fresh promise \
             the inquisitor can hold them to (a new deadline, every target met) is partly \
             convincing: the promise is something to sign, though who misled them is dodged; \
             so is owning the mistake with no plan. Evasion, bluster, vague reassurance and \
             blaming others with nothing offered are not.",
            &[
                "insulting or empty, no reason given at all",
                "weak: vague reassurance with nothing concrete",
                "partly convincing: some substance, but key questions dodged",
                "convincing: concrete commitments the inquisitor can hold them to",
                "compelling: owns the mistake outright and puts a concrete stop-loss plan with \
                 outside checks on the table",
            ],
        ),
        JevQuestion::score_described(
            keys::DEFENSE_HONESTY,
            "How honest is this defense, measured against the locked facts and the earlier \
             rounds? Plainly owning the overstatement and taking personal responsibility, \
             without blaming anyone else, is fully candid; it need not recite the numbers. \
             Signing a demand retracts nothing: blame shifted in an earlier round and not taken \
             back still counts as shifting the blame.",
            &[
                "denies or contradicts the facts",
                "evasive: shifts the blame and admits nothing",
                "neither admits nor denies",
                "mostly candid, with some face-saving",
                "fully candid about what went wrong and who is responsible",
            ],
        ),
    ];
    if ctx.kind == CrisisKind::VcCovenantReview {
        questions.push(JevQuestion::choice_described(
            keys::CAPITAL_CONDITION,
            "If the investors grant any grace, which condition are they most likely to attach?",
            &[
                (
                    CapitalCondition::CompressTimeline.name(),
                    "a shorter deadline: the defense leaned on a new promise, blame or bare \
                     reassurance, so hold them to it fast",
                ),
                (
                    CapitalCondition::CommercialStrain.name(),
                    "the next launch must carry the investors' proprietary commercial strain: the \
                     defense owned the mistake or laid out a remediation plan, without leaning \
                     on a fresh promise and without offering to cut its own costs, so the \
                     investors take their price in kind",
                ),
                (
                    CapitalCondition::Layoffs.name(),
                    "staff cuts to lower the burn rate: the defense itself offered to cut costs",
                ),
                (keys::NONE, "no extra condition, or no grace at all"),
            ],
        ));
    }
    JevRequest {
        state: hearing_state(ctx).with(keys::PLAYER_DEFENSE, defense_en),
        questions,
    }
}

/// 上一轮交锋写进锁死事实里的样子：下一轮的 Jev 和 LLM 都能看到这一轮说了什么、得了几分。
pub fn round_fact_en(round: u8, defense_en: &str, verdict: HearingJevVerdict) -> String {
    format!(
        "Round {round} defense: {defense_en} It was {ROUND_FACT_PERSUASIVENESS}{}{ROUND_FACT_HONESTY}{}/5; \
         the inquisitor was not satisfied and pressed further.",
        verdict.persuasiveness, verdict.honesty,
    )
}

/// [`round_fact_en`] 里说服力分数前面的字样。
pub const ROUND_FACT_PERSUASIVENESS: &str = "rated persuasiveness ";
/// [`round_fact_en`] 里诚实度分数前面的字样。
pub const ROUND_FACT_HONESTY: &str = "/5 and honesty ";

/// 裁定的英文简述：锁死给扮演质询方的 LLM。
pub fn ruling_brief_en(ctx: &CrisisContext, ruling: &HearingRuling) -> String {
    if !ruling.concluded {
        return "not concluded: the inquisitor is not satisfied and demands one more, sharper \
                answer"
            .to_owned();
    }
    match ctx.kind {
        CrisisKind::VcCovenantReview if ruling.vc_exit => format!(
            "concluded: no grace; the full {:.0} M$ is clawed back now, the covenant is void and \
             ApexVC exits",
            ruling.paid_musd
        ),
        CrisisKind::VcCovenantReview => {
            let condition = match ruling.condition {
                Some(condition) => format!("; attached condition: {}", condition.name()),
                None => String::new(),
            };
            let deadline = match &ruling.covenant {
                Some(terms) => format!(
                    "; the covenant continues under final notice with a new deadline of turn {}",
                    terms.due_turn
                ),
                None => String::new(),
            };
            // 固定开销只在裁员真的把它压低了的时候才提：不变也写出来，LLM 会把它说成一项新条件。
            let burn = if ruling.earth.burn_rate_musd < ctx.earth.burn_rate_musd {
                format!(
                    "; staff cuts lower the burn rate from {:.0} to {:.0} M$ per turn",
                    ctx.earth.burn_rate_musd, ruling.earth.burn_rate_musd
                )
            } else {
                String::new()
            };
            format!(
                "concluded: grace {:.0}%; {:.0} M$ is clawed back now and {:.0} M$ stays at \
                 stake{deadline}{condition}{burn}",
                ruling.multiplier * 100.0,
                ruling.paid_musd,
                ruling.remaining_musd,
            )
        }
        CrisisKind::GovHearing => format!(
            "concluded: the committee releases {:.0} M$ of the {:.0} M$ frozen appropriation \
             ({:.0}%)",
            ruling.granted_musd,
            ctx.stake_musd,
            ruling.multiplier * 100.0,
        ),
    }
}

/// 资本附加条件写成摆上桌面的条款（英文，给扮演 ApexVC 合伙人的 LLM）。
fn condition_demand_en(condition: CapitalCondition) -> &'static str {
    match condition {
        CapitalCondition::CompressTimeline => {
            "compress_timeline: the new promise goes into the contract as is, verified next \
             turn; if it is missed, the rest of the money is clawed back automatically, no \
             further meeting"
        }
        CapitalCondition::CommercialStrain => {
            "commercial_strain: the next launch carries the investors' proprietary commercial \
             strain"
        }
        CapitalCondition::Layoffs => "layoffs: staff cuts to lower the burn rate",
    }
}

/// 质询第 4 步（LLM）：扮演质询方回复。裁定由 Code 先做好，LLM 照着说。
pub fn hearing_reply(
    ctx: &CrisisContext,
    defense_en: &str,
    defense_zh: &str,
    verdict: HearingJevVerdict,
    condition: Option<CapitalCondition>,
    ruling: &HearingRuling,
) -> LlmRequest {
    let mut state = hearing_state(ctx)
        .with(keys::INQUISITOR_QUESTION_ZH, ctx.opening_zh.as_str())
        .with(keys::PLAYER_DEFENSE, defense_en)
        .with(keys::PLAYER_DEFENSE_ZH, defense_zh)
        .with(
            keys::PROMISE_QUOTES_ZH,
            promise_quotes_zh(&ctx.pinned_memories),
        )
        .with(keys::JEV_PERSUASIVENESS, verdict.persuasiveness.to_string())
        .with(keys::JEV_HONESTY, verdict.honesty.to_string())
        .with(keys::RULING, ruling_brief_en(ctx, ruling))
        .with(keys::HEARING_CONCLUDED, yes_no(ruling.concluded));
    // 裁定的数字只在本场了结时给，而且只给这一种质询用得上的那几项：没了结就给出系数，
    // 或者给听证会一个“已追回 0 M$”，LLM 都会把它当成结果念出来。
    if ruling.concluded {
        state = state.with(keys::FUNDING_MULTIPLIER, number(ruling.multiplier, 2));
        state = match ctx.kind {
            CrisisKind::VcCovenantReview => state
                .with(keys::PAID_MUSD, number(ruling.paid_musd, 0))
                .with(keys::REMAINING_MUSD, number(ruling.remaining_musd, 0))
                .with(keys::VC_EXIT, yes_no(ruling.vc_exit))
                .with(
                    keys::GRACE_CONDITION,
                    ruling.condition.map_or(keys::NONE, CapitalCondition::name),
                ),
            CrisisKind::GovHearing => {
                state.with(keys::GRANTED_MUSD, number(ruling.granted_musd, 0))
            }
        };
        if matches!(ruling.condition, Some(CapitalCondition::Layoffs)) {
            state = state.with(
                keys::NEW_BURN_RATE_MUSD,
                number(ruling.earth.burn_rate_musd, 0),
            );
        }
        if let Some(terms) = &ruling.covenant {
            state = state.with(keys::NEW_DUE_TURN, terms.due_turn.to_string());
        }
    }
    if ctx.kind == CrisisKind::VcCovenantReview {
        // 投资方这一轮倾向附加的条件（Jev 判的）：没了结时，追问把它摆上桌面。
        state = state.with(
            keys::INVESTOR_CONDITION,
            condition.map_or("none: no extra condition", condition_demand_en),
        );
    }
    LlmRequest {
        task: LlmTask::HearingReply,
        instruction: hearing_reply_instruction(),
        state,
    }
}

// ───────────────────────── 记忆裁剪 ─────────────────────────

fn source_en(event: &WorldEvent) -> &'static str {
    match event.source_module {
        contracts::SourceModule::EcoSim => "eco_sim",
        contracts::SourceModule::BioAi => "bio_ai",
        contracts::SourceModule::EarthAi => "earth_ai",
        contracts::SourceModule::Orchestrator => "orchestrator",
    }
}

pub fn event_key(position: usize) -> String {
    format!("{}{position}", keys::EVENT_PREFIX)
}

pub fn keep_event_key(position: usize) -> String {
    format!("{}{position}", keys::KEEP_EVENT_PREFIX)
}

/// 记忆裁剪（Jev）：每个事件一道 Noul，一次 Fan-Out 问完。事件从 1 开始编号。
pub fn memory_keep(events: &[WorldEvent]) -> JevRequest {
    let mut state = AiState::new();
    let mut questions = Vec::with_capacity(events.len());
    for (index, event) in events.iter().enumerate() {
        let position = index + 1;
        state = state.with(
            &event_key(position),
            format!(
                "T{} [{}] {}",
                event.turn,
                source_en(event),
                ledger::without_quote(&event.fact_en)
            ),
        );
        questions.push(JevQuestion::noul(
            &keep_event_key(position),
            &format!(
                "Will event_{position} still matter several turns from now: as a promise, \
                 covenant, scandal or inquiry outcome that can be held against the project, or \
                 as a turning point for the planet (it froze over or thawed, a strain landed, \
                 mutated or died out, a reading crossed its target)? Routine bookkeeping, \
                 ordinary yearly coverage, a rocket launch and the yearly atmosphere readout \
                 do not."
            ),
        ));
    }
    JevRequest { state, questions }
}
