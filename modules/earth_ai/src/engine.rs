//! `IEarthAIEngine` 的实现：三条流水线，步骤顺序与方案的接口注释一致。
//!
//! - 回合结算：Code 先算事实 → LLM 把发言整理成英文摘要并摘出承诺 → Jev 单次 Fan-Out
//!   → Code 查表结算现金、热度、预期、信任，并决定要不要暴雷、开不开质询
//!   → LLM 写两条头条、一条评论，按需写科学家反馈和质询方开场白。
//! - 质询 / 听证：LLM 把辩护整理成英文摘要 → Jev 单次 Fan-Out 评说服力与诚实度
//!   → Code 折算系数并裁定 → LLM 扮演质询方照裁定回复。
//! - 记忆裁剪：Jev 单次 Fan-Out，每个事件一道 Noul。
//!
//! 引擎不保存任何状态：账本、承诺、对赌条款、核心记忆都由调用方传进来，再带着结果拿回去。
//! AI 调用失败一律在内部降级：回合结算只扣固定收支，质询那一轮不算数，记忆裁剪按事件自带的权重兜底。

use contracts::{
    CrisisContext, CrisisKind, EarthJevVerdict, EarthSnapshot, FinanceReport, HearingJevVerdict,
    HearingRoundResult, IEarthAIEngine, MediaAngle, PlanetDelta, PlanetSnapshot, Scientist,
    SourceModule, TurnEarthOutcome, WorldEvent,
};

use crate::drafts::{
    self, DefenseBriefDraft, HearingReplyDraft, StatementBriefDraft, TheatreDraft,
};
use crate::facts::TurnFacts;
use crate::ledger::{self, CapitalCondition, PromiseCheck, PromiseMemory, PromiseOutcome};
use crate::policy;
use crate::ports::{AiError, JevJudge, LlmGenerator, LlmTask};
use crate::prompts::{self, TheatreSections, keys};
use crate::scripted::{ScriptedJev, ScriptedLlm};
use crate::settlement::{
    self, CovenantClosure, CrisisPlan, CrisisTrigger, GrantBlock, HearingRuling, NewPromise,
    TurnSettlement,
};
use crate::trace::{TraceLog, TracedJev, TracedLlm};

// 各类事件的记忆权重 (0-1)。
const FINANCE_WEIGHT: f64 = 0.1;
const PRESS_WEIGHT: f64 = 0.2;
const PROMISE_WEIGHT: f64 = 0.9;
const PROMISE_DUE_WEIGHT: f64 = 0.7;
const COVENANT_SIGNED_WEIGHT: f64 = 0.8;
const COVENANT_FULFILLED_WEIGHT: f64 = 0.6;
const AUTO_CLAWBACK_WEIGHT: f64 = 0.9;
const SCANDAL_WEIGHT: f64 = 0.9;
const GRANT_SHELVED_WEIGHT: f64 = 0.4;
const TEAM_CONFLICT_WEIGHT: f64 = 0.6;
const CRISIS_WEIGHT: f64 = 0.5;
const HEARING_OUTCOME_WEIGHT: f64 = 0.85;
const UNAVAILABLE_WEIGHT: f64 = 0.1;

/// 记忆裁剪时 Jev 不可用：事件自带的记忆权重不低于它的才留下。
const MEMORY_FALLBACK_WEIGHT: f64 = 0.8;

/// 地球资本、舆论与博弈剧场引擎。
pub struct EarthAiEngine {
    jev: Box<dyn JevJudge>,
    llm: Box<dyn LlmGenerator<LlmTask>>,
}

impl EarthAiEngine {
    /// 用给定的 Jev 与 LLM 实现装配引擎。
    pub fn new(jev: Box<dyn JevJudge>, llm: Box<dyn LlmGenerator<LlmTask>>) -> Self {
        Self { jev, llm }
    }

    /// 硬编码阶段的装配：剧本 Jev + 剧本 LLM，不发任何网络请求。
    pub fn scripted() -> Self {
        Self::new(Box::new(ScriptedJev), Box::new(ScriptedLlm))
    }

    /// 同 [`EarthAiEngine::scripted`]，并记录每一次 AI 调用，供体验台展示原始问答与耗时。
    pub fn scripted_with_trace() -> (Self, TraceLog) {
        let log = TraceLog::new();
        let engine = Self::new(
            Box::new(TracedJev::new(Box::new(ScriptedJev), log.clone())),
            Box::new(TracedLlm::new(Box::new(ScriptedLlm), "剧本", log.clone())),
        );
        (engine, log)
    }

    /// 接入真实 AI：Jev 读 `JEV_KEY`，LLM 读 `CLAUDE_KEY`（配了 `DPSK_KEY` 时 Claude 拒答由
    /// DeepSeek 兜底）。缺 key 时返回错误，由调用方决定退回剧本。
    pub fn live_from_env() -> Result<Self, AiError> {
        Ok(Self::new(
            ai_infra::live::jev_from_env::<LlmTask>(None)?,
            ai_infra::live::llm_from_env::<LlmTask>(None)?,
        ))
    }

    /// 同 [`EarthAiEngine::live_from_env`]，并记录每一次 AI 调用。
    pub fn live_from_env_with_trace() -> Result<(Self, TraceLog), AiError> {
        let log = TraceLog::new();
        let engine = Self::new(
            ai_infra::live::jev_from_env::<LlmTask>(Some(&log))?,
            ai_infra::live::llm_from_env::<LlmTask>(Some(&log))?,
        );
        Ok((engine, log))
    }

    /// 回合第 1 步：LLM 把中文发言整理成英文摘要，并摘出承诺和验收它的读数。
    fn brief_statement(
        &self,
        facts: &TurnFacts,
        statement_zh: &str,
    ) -> Result<StatementBriefDraft, AiError> {
        let json = self
            .llm
            .generate(&prompts::brief_statement(facts, statement_zh))?;
        drafts::parse(&json)
    }

    /// 回合第 2 步：Jev 单次 Fan-Out，舆论、资本、团队的八个问题一次问完。
    fn judge_turn(
        &self,
        facts: &TurnFacts,
        statement_en: &str,
    ) -> Result<EarthJevVerdict, AiError> {
        let answers = self.jev.fan_out(&prompts::turn_eval(facts, statement_en))?;
        let levels = prompts::TURN_SCORE_LEVELS;
        let angle = answers.choice(keys::DOMINANT_MEDIA_ANGLE)?;
        Ok(EarthJevVerdict {
            public_excitement: answers.score(keys::PUBLIC_EXCITEMENT, levels)?,
            hype_gap: answers.score(keys::SPIN_AND_HYPE_GAP, levels)?,
            media_scandal: answers.noul(keys::MEDIA_SCANDAL_TRIGGERED)?,
            vc_alarm: answers.noul(keys::VC_ALARM_TRIGGERED)?,
            gov_grant_approved: answers.noul(keys::GOV_GRANT_APPROVED)?,
            media_angle: prompts::angle_from_choice(angle).ok_or_else(|| {
                AiError::InvalidResponse(format!("认不出的舆论定调选项：{angle}"))
            })?,
            reacting_scientist: prompts::scientist_from_choice(
                answers.choice(keys::REACTING_SCIENTIST)?,
            ),
            team_conflict: answers.noul(keys::TEAM_CONFLICT)?,
        })
    }

    /// 质询第 1 步：LLM 把中文辩护整理成英文摘要。
    fn brief_defense(&self, ctx: &CrisisContext, defense_zh: &str) -> Result<String, AiError> {
        let json = self
            .llm
            .generate(&prompts::brief_defense(ctx, defense_zh))?;
        let draft: DefenseBriefDraft = drafts::parse(&json)?;
        Ok(draft.summary_en.trim().to_owned())
    }

    /// 质询第 2 步：Jev 单次 Fan-Out 评说服力与诚实度；对赌质询顺带判资本附加条件。
    fn judge_defense(
        &self,
        ctx: &CrisisContext,
        defense_en: &str,
    ) -> Result<(HearingJevVerdict, Option<CapitalCondition>), AiError> {
        let answers = self.jev.fan_out(&prompts::hearing_eval(ctx, defense_en))?;
        let levels = prompts::HEARING_SCORE_LEVELS;
        let verdict = HearingJevVerdict {
            persuasiveness: answers.score(keys::DEFENSE_PERSUASIVENESS, levels)?,
            honesty: answers.score(keys::DEFENSE_HONESTY, levels)?,
        };
        let condition = match ctx.kind {
            CrisisKind::VcCovenantReview => answers
                .choice(keys::CAPITAL_CONDITION)
                .ok()
                .and_then(CapitalCondition::from_name),
            CrisisKind::GovHearing => None,
        };
        Ok((verdict, condition))
    }
}

impl IEarthAIEngine for EarthAiEngine {
    fn settle_turn_pr_and_finance(
        &self,
        earth: &EarthSnapshot,
        planet: &PlanetSnapshot,
        planet_delta: &PlanetDelta,
        pr_statement_zh: &str,
        year_events: &[WorldEvent],
        pinned_memories: &[String],
    ) -> TurnEarthOutcome {
        // 0. Code 先算事实：这一年变了多少、现在是多少、出了什么大事、承诺到没到期
        //    （到期的对照读数判好）、对赌进度如何。
        let facts = TurnFacts::compute(earth, planet, planet_delta, year_events, pinned_memories);
        let statement_zh = pr_statement_zh.trim();
        let held_press_conference = !statement_zh.is_empty();

        // 1. LLM：发言 → 英文摘要 + 承诺。没开发布会就没有这一步。
        let brief = if held_press_conference {
            match self.brief_statement(&facts, statement_zh) {
                Ok(brief) => brief,
                Err(error) => {
                    return fixed_costs_only(
                        &facts,
                        held_press_conference,
                        &[],
                        "整理发言摘要",
                        &error,
                    );
                }
            }
        } else {
            StatementBriefDraft {
                summary_en: prompts::NO_STATEMENT_EN.to_owned(),
                promises: Vec::new(),
            }
        };
        let statement_en = brief.summary_en.trim();
        let new_promises: Vec<NewPromise> = brief
            .promises
            .iter()
            .map(|promise| NewPromise {
                claim_en: promise.claim_en.trim().trim_end_matches('.').to_owned(),
                due_in_years: promise.deadline_years(),
                quote_zh: promise.quote_zh.trim().to_owned(),
                // 验收标准在入账这一刻由 Code 定死：“翻一番”以今年的读数为基准。
                check: PromiseCheck::from_target(
                    &promise.metric,
                    &promise.target_kind,
                    promise.target_value,
                    planet,
                ),
            })
            .collect();

        // 2. Jev 单次 Fan-Out：公众兴奋 / 画饼指数 / 媒体暴雷 / VC 警报 / 拨款 / 定调 / 科学家。
        let verdict = match self.judge_turn(&facts, statement_en) {
            Ok(verdict) => verdict,
            Err(error) => {
                return fixed_costs_only(
                    &facts,
                    held_press_conference,
                    &new_promises,
                    "Jev 评估",
                    &error,
                );
            }
        };

        // 3. Code 查表结算，并决定路由：暴雷、注资、对赌了结、要不要开质询。
        let settlement =
            settlement::settle_turn(&facts, Some(&verdict), held_press_conference, &new_promises);

        // 4. LLM 回合剧场：头条和评论每年都有；科学家和质询方由 Code 点名才写。
        let sections = TheatreSections {
            scientist: verdict
                .reacting_scientist
                .map(|scientist| (scientist, settlement.team_conflict)),
            crisis: settlement.crisis,
        };
        let request = prompts::turn_theatre(
            &facts,
            statement_en,
            statement_zh,
            &verdict,
            &settlement,
            sections,
        );
        // 剧场写不出来不影响账本：这一年没有头条，钱和情绪照常结算。
        let theatre: Option<TheatreDraft> = self
            .llm
            .generate(&request)
            .and_then(|json| drafts::parse(&json))
            .ok();

        let mut headlines_zh = Vec::new();
        let mut scientist_feedback_zh = None;
        let mut crisis_opening_zh = None;
        if let Some(draft) = theatre {
            headlines_zh = draft.headlines_zh;
            headlines_zh.push(drafts::comment_line(draft.sharp_comment_zh));
            scientist_feedback_zh = sections.scientist.and_then(|(_, open_conflict)| {
                draft
                    .scientist_feedback_zh
                    .map(|text| drafts::rein_in_scientist(text, open_conflict))
            });
            crisis_opening_zh = draft.inquiry_opening_zh;
        }

        // 5. 组装：危机上下文带齐一场质询需要的全部信息，引擎自己不记。
        let crisis = settlement.crisis.map(|plan| {
            crisis_context(
                &facts,
                statement_en,
                Some(&verdict),
                &settlement,
                plan,
                crisis_opening_zh,
            )
        });
        let events = turn_events(&facts, Some((&verdict, statement_en)), &settlement);
        TurnEarthOutcome {
            earth: settlement.earth,
            finance: settlement.finance,
            verdict: Some(verdict),
            headlines_zh,
            scientist_feedback_zh,
            crisis,
            events,
        }
    }

    fn run_crisis_hearing_round(
        &self,
        crisis_ctx: &CrisisContext,
        player_defense_zh: &str,
    ) -> HearingRoundResult {
        let defense_zh = player_defense_zh.trim();

        // 1. LLM：辩护 → 英文摘要。一言不发就没有这一步。
        let defense_en = if defense_zh.is_empty() {
            prompts::NO_DEFENSE_EN.to_owned()
        } else {
            match self.brief_defense(crisis_ctx, defense_zh) {
                Ok(summary) => summary,
                Err(error) => return round_void(crisis_ctx, "整理辩护摘要", &error),
            }
        };

        // 2. Jev 单次 Fan-Out：说服力、诚实度，对赌质询再加资本附加条件。
        let (verdict, condition) = match self.judge_defense(crisis_ctx, &defense_en) {
            Ok(judged) => judged,
            Err(error) => return round_void(crisis_ctx, "Jev 评估", &error),
        };

        // 3. Code 折算系数并裁定：追回多少、发放多少、要不要再问一轮。
        let ruling = settlement::rule_hearing(crisis_ctx, verdict, condition);

        // 4. LLM 扮演质询方，照裁定回复；写不出来就由 Code 宣读裁定。
        let request = prompts::hearing_reply(
            crisis_ctx,
            &defense_en,
            defense_zh,
            verdict,
            condition,
            &ruling,
        );
        let reply_zh = self
            .llm
            .generate(&request)
            .and_then(|json| drafts::parse::<HearingReplyDraft>(&json))
            .map_or_else(
                |_| {
                    format!(
                        "（质询方的原话没能送达。裁定：{}）",
                        ruling_zh(crisis_ctx, &ruling)
                    )
                },
                |draft| draft.reply_zh,
            );

        // 5. 没结束：把这一轮写进下一轮的上下文；结束：记一条结果事件。
        let (next_round, events) = if ruling.concluded {
            (None, vec![hearing_outcome_event(crisis_ctx, &ruling)])
        } else {
            let mut facts_en = crisis_ctx.facts_en.clone();
            facts_en.push(prompts::round_fact_en(
                crisis_ctx.round,
                &defense_en,
                verdict,
            ));
            (
                Some(CrisisContext {
                    round: crisis_ctx.round.saturating_add(1),
                    opening_zh: reply_zh.clone(),
                    facts_en,
                    ..crisis_ctx.clone()
                }),
                Vec::new(),
            )
        };
        HearingRoundResult {
            verdict: Some(verdict),
            funding_multiplier: ruling.multiplier,
            reply_zh,
            next_round,
            earth: ruling.earth,
            events,
        }
    }

    fn prune_long_term_memories(&self, recent_events: &[WorldEvent]) -> Vec<String> {
        if recent_events.is_empty() {
            return Vec::new();
        }
        let keep: Vec<bool> = match self.jev.fan_out(&prompts::memory_keep(recent_events)) {
            Ok(answers) => (1..=recent_events.len())
                .map(|position| {
                    answers
                        .noul(&prompts::keep_event_key(position))
                        .is_ok_and(|probability| probability > policy::MEMORY_KEEP_THRESHOLD)
                })
                .collect(),
            // Jev 不可用：按事件自带的记忆权重兜底，不让承诺和丑闻因为一次故障被忘掉。
            Err(_) => recent_events
                .iter()
                .map(|event| event.memory_weight >= MEMORY_FALLBACK_WEIGHT)
                .collect(),
        };
        recent_events
            .iter()
            .zip(keep)
            .filter(|(_, keep)| *keep)
            .map(|(event, _)| ledger::memory_line(event))
            .collect()
    }
}

// ───────────────────────── 回合结算的收尾 ─────────────────────────

fn earth_event(turn: u32, memory_weight: f64, fact_en: String, display_zh: String) -> WorldEvent {
    WorldEvent {
        turn,
        source_module: SourceModule::EarthAi,
        fact_en,
        display_zh,
        memory_weight,
    }
}

/// 舆论定调的中文说法。
pub fn angle_zh(angle: MediaAngle) -> &'static str {
    match angle {
        MediaAngle::Miracle => "奇迹",
        MediaAngle::Mediocre => "平庸",
        MediaAngle::EcoColonialism => "生态殖民争议",
        MediaAngle::Scam => "骗局",
    }
}

fn scientist_name(scientist: Scientist) -> &'static str {
    match scientist {
        Scientist::DrChen => "Dr. Chen",
        Scientist::DrVance => "Dr. Vance",
    }
}

fn trigger_en(trigger: CrisisTrigger) -> &'static str {
    match trigger {
        CrisisTrigger::CovenantDue => "the deadline was reached without meeting the target",
        CrisisTrigger::VcAlarm => "investor alarm before the deadline",
        CrisisTrigger::MediaScandal => "press exposure",
    }
}

/// AI 给不出评估的一年：只结算固定收支。对赌和承诺的倒计时是 Code 的事，照常进行。
fn fixed_costs_only(
    facts: &TurnFacts,
    held_press_conference: bool,
    new_promises: &[NewPromise],
    step: &str,
    error: &AiError,
) -> TurnEarthOutcome {
    let settlement = settlement::settle_turn(facts, None, held_press_conference, new_promises);
    let mut events = turn_events(facts, None, &settlement);
    events.push(earth_event(
        facts.turn,
        UNAVAILABLE_WEIGHT,
        format!(
            "Earth-side evaluation was unavailable at turn {}: only fixed costs were settled.",
            facts.turn
        ),
        format!("地球端评估不可用（{step}：{error}），这一年只结算固定收支"),
    ));
    let crisis = settlement.crisis.map(|plan| {
        crisis_context(
            facts,
            prompts::NO_STATEMENT_EN,
            None,
            &settlement,
            plan,
            None,
        )
    });
    TurnEarthOutcome {
        earth: settlement.earth,
        finance: settlement.finance,
        verdict: None,
        headlines_zh: Vec::new(),
        scientist_feedback_zh: None,
        crisis,
        events,
    }
}

/// 一场质询的上下文：筹码、开场白、从账本切出来的锁死事实。
fn crisis_context(
    facts: &TurnFacts,
    statement_en: &str,
    verdict: Option<&EarthJevVerdict>,
    settlement: &TurnSettlement,
    plan: CrisisPlan,
    opening_zh: Option<String>,
) -> CrisisContext {
    let mut facts_en = vec![
        format!(
            "Turn {} planetary data: {}",
            facts.turn,
            facts.planet_brief_en()
        ),
        format!("Press line this turn: {statement_en}"),
    ];
    if let Some(verdict) = verdict {
        facts_en.push(format!(
            "Jev read of the press line: public excitement {}/10, spin {}/10, scandal \
             probability {:.2}; the press {} this turn.",
            verdict.public_excitement,
            verdict.hype_gap,
            verdict.media_scandal,
            if settlement.scandal {
                "exposed the gap"
            } else {
                "did not expose anything"
            },
        ));
    }
    let covenant = facts.covenant_brief_en();
    if covenant != keys::NONE {
        facts_en.push(format!("VC covenant: {covenant}"));
    }
    let due = facts.due_promises_brief_en();
    if due != keys::NONE {
        facts_en.push(format!("Promises that came due this turn: {due}"));
    }
    facts_en.push(format!(
        "Inquiry trigger: {}; {:.0} M$ at stake.",
        trigger_en(plan.trigger),
        plan.stake_musd
    ));

    let opening_zh = opening_zh
        .map(|opening| opening.trim().to_owned())
        .filter(|opening| !opening.is_empty())
        .unwrap_or_else(|| match plan.kind {
            CrisisKind::VcCovenantReview => format!(
                "ApexVC 合伙人要求当面解释：{:.0} M$ 的追回条款已经摆上桌面。",
                plan.stake_musd
            ),
            CrisisKind::GovHearing => format!(
                "议会听证会开庭：{:.0} M$ 续拨款已经冻结，请总工程师作出解释。",
                plan.stake_musd
            ),
        });
    CrisisContext {
        turn: facts.turn,
        kind: plan.kind,
        round: 1,
        max_rounds: policy::HEARING_MAX_ROUNDS,
        stake_musd: plan.stake_musd,
        opening_zh,
        facts_en,
        earth: settlement.earth.clone(),
        pinned_memories: facts.memories_with_this_year(),
    }
}

/// 年终账目的中文一行：只列发生了的收支。
fn finance_display_zh(finance: &FinanceReport) -> String {
    let mut parts = vec![format!("固定开销 −{:.0}", finance.burn_musd)];
    let mut push = |label: &str, sign: char, amount: f64| {
        if amount > 0.0 {
            parts.push(format!("{label} {sign}{amount:.0}"));
        }
    };
    push("发布会", '−', finance.pr_spend_musd);
    push("政府拨款", '+', finance.gov_grant_musd);
    push("ApexVC 注资", '+', finance.vc_funding_musd);
    push("众筹", '+', finance.public_funding_musd);
    push("对赌扣款", '−', finance.covenant_penalty_musd);
    format!(
        "年终账目：现金 {:.0} → {:.0} M$（{}）",
        finance.cash_before_musd,
        finance.cash_after_musd,
        parts.join("，")
    )
}

/// 这一年写进事件账本的事。`press` 是 Jev 的评估和发言摘要；AI 没给出评估的年份为 `None`。
fn turn_events(
    facts: &TurnFacts,
    press: Option<(&EarthJevVerdict, &str)>,
    settlement: &TurnSettlement,
) -> Vec<WorldEvent> {
    let turn = facts.turn;
    let finance = &settlement.finance;
    let mut events = vec![earth_event(
        turn,
        FINANCE_WEIGHT,
        format!(
            "Year-end books for turn {turn}: cash {:.0} -> {:.0} M$ (burn -{:.0}, press \
             conference -{:.0}, government grant +{:.0}, ApexVC +{:.0}, crowdfunding +{:.0}, \
             clawback -{:.0}).",
            finance.cash_before_musd,
            finance.cash_after_musd,
            finance.burn_musd,
            finance.pr_spend_musd,
            finance.gov_grant_musd,
            finance.vc_funding_musd,
            finance.public_funding_musd,
            finance.covenant_penalty_musd,
        ),
        finance_display_zh(finance),
    )];

    if let Some((verdict, statement_en)) = press {
        events.push(earth_event(
            turn,
            PRESS_WEIGHT,
            format!(
                "Press line at turn {turn}: {statement_en} Coverage framed it as {} (public \
                 excitement {}/10, spin {}/10).",
                prompts::angle_choice(verdict.media_angle),
                verdict.public_excitement,
                verdict.hype_gap,
            ),
            format!(
                "舆论定调：{}（公众兴奋度 {}/10，画饼指数 {}/10）",
                angle_zh(verdict.media_angle),
                verdict.public_excitement,
                verdict.hype_gap,
            ),
        ));
    }

    for made in &settlement.promises_made {
        let deadline = match made.record.due_turn {
            Some(due) => format!("第 {due} 回合到期"),
            None => "没有期限".to_owned(),
        };
        events.push(earth_event(
            turn,
            PROMISE_WEIGHT,
            ledger::promise_fact_en(&made.record.claim_en, made.record.due_turn, &made.quote_zh),
            format!("立下承诺（{deadline}）：“{}”", made.quote_zh),
        ));
    }

    for closed in &settlement.promises_closed {
        let said = match PromiseMemory::find(&facts.memories, closed) {
            Some(memory) => format!("“{}”", memory.quote_zh),
            // 原话不在核心记忆里：只剩账本上的英文条目。
            None => format!("{}（原话已不在核心记忆里）", closed.claim_en),
        };
        let outcome = closed
            .closed
            .map_or(PromiseOutcome::Unchecked, |(_, outcome)| outcome);
        let (verdict_en, verdict_zh) = match &closed.check {
            Some(check) => {
                let reading = check.metric.read(&facts.planet);
                (
                    format!(
                        ": {} (target {}, reading {})",
                        outcome.name(),
                        check.render(),
                        check.metric.value_en(reading)
                    ),
                    format!("——{}（{}）", outcome.name_zh(), check.reading_zh(reading)),
                )
            }
            None => (String::new(), format!("——{}", outcome.name_zh())),
        };
        events.push(earth_event(
            turn,
            PROMISE_DUE_WEIGHT,
            format!(
                "The pledge made at turn {} to {} came due at turn {turn}{verdict_en}.",
                closed.made_turn, closed.claim_en
            ),
            format!("第 {} 回合的承诺到期：{said}{verdict_zh}", closed.made_turn),
        ));
    }

    if let Some(terms) = &settlement.new_covenant {
        events.push(earth_event(
            turn,
            COVENANT_SIGNED_WEIGHT,
            format!(
                "ApexVC injected {:.0} M$ under a covenant: cumulative habitability {} by turn \
                 {}, or {:.0} M$ is clawed back.",
                finance.vc_funding_musd,
                ledger::signed(terms.target),
                terms.due_turn,
                terms.clawback_musd,
            ),
            format!(
                "ApexVC 注资 {:.0} M$，签下对赌：第 {} 回合前宜居指数累计 {}，否则追回 {:.0} M$",
                finance.vc_funding_musd,
                terms.due_turn,
                ledger::signed(terms.target),
                terms.clawback_musd,
            ),
        ));
    }

    match &settlement.covenant_closure {
        Some(CovenantClosure::Fulfilled(terms)) => events.push(earth_event(
            turn,
            COVENANT_FULFILLED_WEIGHT,
            format!(
                "ApexVC covenant fulfilled at turn {turn}: cumulative habitability {} against a \
                 target of {}; the clawback clause is released.",
                ledger::signed(terms.progress),
                ledger::signed(terms.target),
            ),
            format!(
                "对赌达标：宜居指数累计 {}（目标 {}），ApexVC 解除追回条款",
                ledger::signed(terms.progress),
                ledger::signed(terms.target),
            ),
        )),
        Some(CovenantClosure::AutoClawback(terms)) => events.push(earth_event(
            turn,
            AUTO_CLAWBACK_WEIGHT,
            format!(
                "ApexVC covenant lapsed under final notice at turn {turn}: {:.0} M$ clawed back \
                 automatically and ApexVC exits.",
                terms.clawback_musd
            ),
            format!(
                "最后通牒到期仍未达标：ApexVC 自动划走 {:.0} M$ 并撤资",
                terms.clawback_musd
            ),
        )),
        None => {}
    }

    if let Some((verdict, _)) = press {
        if settlement.scandal {
            events.push(earth_event(
                turn,
                SCANDAL_WEIGHT,
                format!(
                    "Media scandal at turn {turn}: the press exposed the gap between the \
                     project's public line and the telemetry (Jev scandal probability {:.2}).",
                    verdict.media_scandal
                ),
                "媒体暴雷：通稿和遥测的差距被扒了出来".to_owned(),
            ));
        }
        if settlement.grant_block == Some(GrantBlock::LowPublicHype) {
            events.push(earth_event(
                turn,
                GRANT_SHELVED_WEIGHT,
                format!(
                    "Government grant shelved at turn {turn}: approved by the science bureau, \
                     but public interest was too low to make the budget."
                ),
                "政府拨款被搁置：科研局批了，但公众热度太低，议会没排进预算".to_owned(),
            ));
        }
        if let (true, Some(scientist)) = (settlement.team_conflict, verdict.reacting_scientist) {
            let name = scientist_name(scientist);
            events.push(earth_event(
                turn,
                TEAM_CONFLICT_WEIGHT,
                format!(
                    "Open conflict in the science team at turn {turn}: {name} formally objected \
                     to the press line and raised the prospect of leaving (Jev conflict \
                     probability {:.2}).",
                    verdict.team_conflict
                ),
                format!("团队矛盾公开化：{name} 就今年的发布会口径正式提出异议"),
            ));
        }
    }

    if let Some(plan) = settlement.crisis {
        events.push(match plan.kind {
            CrisisKind::VcCovenantReview => earth_event(
                turn,
                CRISIS_WEIGHT,
                format!(
                    "ApexVC summoned the chief engineer for an emergency review at turn {turn} \
                     ({:.0} M$ at stake; trigger: {}).",
                    plan.stake_musd,
                    trigger_en(plan.trigger)
                ),
                format!("ApexVC 发起紧急质询（筹码 {:.0} M$）", plan.stake_musd),
            ),
            CrisisKind::GovHearing => earth_event(
                turn,
                CRISIS_WEIGHT,
                format!(
                    "Parliament summoned the chief engineer at turn {turn}; a {:.0} M$ \
                     appropriation is frozen.",
                    plan.stake_musd
                ),
                format!("议会召开听证会（冻结续拨款 {:.0} M$）", plan.stake_musd),
            ),
        });
    }
    events
}

// ───────────────────────── 质询的收尾 ─────────────────────────

/// AI 给不出评估的一轮：不算数，原样再来。
fn round_void(ctx: &CrisisContext, step: &str, error: &AiError) -> HearingRoundResult {
    HearingRoundResult {
        verdict: None,
        funding_multiplier: 0.0,
        reply_zh: format!(
            "（质询方没能听到这番话：{step}失败——{error}。这一轮不算数，可以重新作答。）"
        ),
        next_round: Some(ctx.clone()),
        earth: ctx.earth.clone(),
        events: Vec::new(),
    }
}

/// 裁定的中文说法。
pub fn ruling_zh(ctx: &CrisisContext, ruling: &HearingRuling) -> String {
    if !ruling.concluded {
        return "质询方没有被说服，要求给出更具体的回答".to_owned();
    }
    match ctx.kind {
        CrisisKind::VcCovenantReview if ruling.vc_exit => {
            format!("ApexVC 全额追回 {:.0} M$，对赌作废，撤资", ruling.paid_musd)
        }
        CrisisKind::VcCovenantReview => {
            let deadline = match &ruling.covenant {
                Some(terms) => format!("，第 {} 回合验收", terms.due_turn),
                None => String::new(),
            };
            let condition = match ruling.condition {
                Some(condition) => format!("，附加条件：{}", condition.name_zh()),
                None => String::new(),
            };
            if ruling.paid_musd > 0.0 {
                format!(
                    "ApexVC 当场追回 {:.0} M$，剩余 {:.0} M$ 留在对赌里（最后通牒{deadline}{condition}）",
                    ruling.paid_musd, ruling.remaining_musd
                )
            } else {
                format!(
                    "ApexVC 一分钱没追，{:.0} M$ 全部留在对赌里（最后通牒{deadline}{condition}）",
                    ruling.remaining_musd
                )
            }
        }
        CrisisKind::GovHearing if ruling.granted_musd <= 0.0 => {
            format!("听证会取消了全部 {:.0} M$ 续拨款", ctx.stake_musd)
        }
        CrisisKind::GovHearing if ruling.granted_musd >= ctx.stake_musd => {
            format!("听证会全额解冻 {:.0} M$ 续拨款", ruling.granted_musd)
        }
        CrisisKind::GovHearing => format!(
            "听证会只解冻了 {:.0} M$ 续拨款（冻结额 {:.0} M$）",
            ruling.granted_musd, ctx.stake_musd
        ),
    }
}

fn hearing_outcome_event(ctx: &CrisisContext, ruling: &HearingRuling) -> WorldEvent {
    let forum = match ctx.kind {
        CrisisKind::VcCovenantReview => "ApexVC covenant inquiry",
        CrisisKind::GovHearing => "Parliamentary hearing",
    };
    earth_event(
        ctx.turn,
        HEARING_OUTCOME_WEIGHT,
        format!(
            "{forum} at turn {} {}.",
            ctx.turn,
            prompts::ruling_brief_en(ctx, ruling)
        ),
        format!("质询结果：{}", ruling_zh(ctx, ruling)),
    )
}
