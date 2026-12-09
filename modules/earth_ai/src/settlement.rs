//! Code 账本结算：拿到 Jev 的原始分之后，按 `policy` 里写死的表把钱和情绪值算出来，
//! 顺带决定路由——要不要暴雷、要不要开质询 / 听证会、对赌怎么了结。
//!
//! 这里没有任何 AI 调用，也不写台词。

use contracts::{
    CrisisContext, CrisisKind, EarthJevVerdict, EarthSnapshot, FinanceReport, HearingJevVerdict,
    MVP_TOTAL_TURNS,
};

use crate::facts::{CovenantView, PromiseEntry, TurnFacts};
use crate::ledger::{CapitalCondition, CovenantTerms, PromiseCheck, PromiseRecord};
use crate::policy;

// ───────────────────────── 回合结算 ─────────────────────────

/// 发言里摘出来、等着入账的一条承诺。
#[derive(Debug, Clone, PartialEq)]
pub struct NewPromise {
    pub claim_en: String,
    pub due_in_years: Option<u32>,
    pub quote_zh: String,
    /// 验收标准：Code 按 LLM 摘出的目标、以本年行星快照为基准定死；承诺不涉及读数时为 `None`。
    pub check: Option<PromiseCheck>,
}

/// 危机是怎么触发的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrisisTrigger {
    /// 对赌到期未达标。
    CovenantDue,
    /// 对赌还没到期，但 ApexVC 已经坐不住了。
    VcAlarm,
    /// 媒体暴雷，议会接手。
    MediaScandal,
}

/// Code 决定要开的一场质询 / 听证会。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrisisPlan {
    pub kind: CrisisKind,
    pub trigger: CrisisTrigger,
    pub stake_musd: f64,
}

/// 对赌在这一回合的了结方式。
#[derive(Debug, Clone, PartialEq)]
pub enum CovenantClosure {
    /// 达标，条款解除。
    Fulfilled(CovenantTerms),
    /// 最后通牒到期仍未达标：不开会，直接扣款。
    AutoClawback(CovenantTerms),
}

/// 政府拨款这一年没到账的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GrantBlock {
    /// 暴雷当年不拨款。
    Scandal,
    /// 科研局没批。
    NotApproved,
    /// 批了，但公众热度太低，被议会搁置。
    LowPublicHype,
    /// 批了，但政府信任太低，够不上任何一档拨款。
    LowTrust,
}

/// 一条新入账的承诺：账本记录加玩家原话。
#[derive(Debug, Clone, PartialEq)]
pub struct PromiseMade {
    pub record: PromiseRecord,
    pub quote_zh: String,
}

/// 一个回合的结算结果。
#[derive(Debug, Clone, PartialEq)]
pub struct TurnSettlement {
    pub earth: EarthSnapshot,
    pub finance: FinanceReport,
    /// 媒体是否暴雷。
    pub scandal: bool,
    /// 科学家的矛盾是否公开化。
    pub team_conflict: bool,
    /// 本回合 ApexVC 注资签下的对赌。
    pub new_covenant: Option<CovenantTerms>,
    pub covenant_closure: Option<CovenantClosure>,
    /// 批没批拨款；拿到拨款时为 `None`。
    pub grant_block: Option<GrantBlock>,
    pub promises_made: Vec<PromiseMade>,
    /// 本回合到期、结账的承诺。
    pub promises_closed: Vec<PromiseRecord>,
    pub crisis: Option<CrisisPlan>,
}

/// 结算一个回合。
///
/// `verdict` 为 `None`（Jev 没能给出评估）时只结算固定收支：扣固定开销和发布会花费，
/// 情绪值不动、没有任何进账。对赌和承诺的倒计时是 Code 自己的事，照常进行。
pub fn settle_turn(
    facts: &TurnFacts,
    verdict: Option<&EarthJevVerdict>,
    held_press_conference: bool,
    new_promises: &[NewPromise],
) -> TurnSettlement {
    let before = &facts.earth;
    let turn = facts.turn;
    let mut earth = before.clone();

    let scandal = verdict.is_some_and(|v| v.media_scandal > policy::SCANDAL_THRESHOLD);
    let team_conflict = verdict.is_some_and(|v| {
        v.reacting_scientist.is_some() && v.team_conflict > policy::TEAM_CONFLICT_THRESHOLD
    });

    // —— 公众：热度、众筹、心理预期 ——
    let mut public_funding = 0.0;
    if let Some(v) = verdict {
        let excitement = policy::tier_index(v.public_excitement, 10);
        let gap = policy::tier_index(v.hype_gap, 10);
        earth.hype_expectation += policy::EXPECTATION_BY_GAP[gap];
        if scandal {
            earth.public_hype += policy::SCANDAL_HYPE_CRASH;
        } else {
            earth.public_hype += policy::HYPE_BY_EXCITEMENT[excitement];
            public_funding = policy::CROWDFUND_BY_EXCITEMENT[excitement];
        }
    }

    // —— 政府：信任、拨款 ——
    let mut gov_grant = 0.0;
    let mut grant_block = None;
    if let Some(v) = verdict {
        let by_gap = policy::GOV_TRUST_BY_GAP[policy::tier_index(v.hype_gap, 10)];
        // 没开发布会：没有可以加分的坦诚，只有隐瞒会扣分。
        earth.gov_trust += if held_press_conference {
            by_gap
        } else {
            by_gap.min(0.0)
        };
        if scandal {
            earth.gov_trust += policy::SCANDAL_GOV_TRUST_CRASH;
            grant_block = Some(GrantBlock::Scandal);
        } else if v.gov_grant_approved <= policy::GOV_GRANT_THRESHOLD {
            grant_block = Some(GrantBlock::NotApproved);
        } else if policy::clamp_index(earth.public_hype) < policy::GRANT_MIN_PUBLIC_HYPE {
            // 议会年底排预算，看的是这一年发布会之后的热度。
            grant_block = Some(GrantBlock::LowPublicHype);
        } else {
            match policy::grant_by_trust(before.gov_trust) {
                Some(amount) => gov_grant = amount,
                None => grant_block = Some(GrantBlock::LowTrust),
            }
        }
    }

    // —— ApexVC：耐心、对赌倒计时、注资 ——
    let alarmed = verdict.is_some_and(|v| v.vc_alarm > policy::VC_ALARM_THRESHOLD);
    if let Some(v) = verdict {
        earth.vc_patience += policy::vc_patience_by_alarm(v.vc_alarm);
    }
    let mut vc_funding = 0.0;
    let mut covenant_penalty = 0.0;
    let mut new_covenant = None;
    let mut covenant_closure = None;
    let mut crisis = None;
    match &facts.covenant {
        CovenantView::Tracked(terms) => {
            let review = |trigger| CrisisPlan {
                kind: CrisisKind::VcCovenantReview,
                trigger,
                stake_musd: terms.clawback_musd,
            };
            if terms.is_met() {
                earth.active_covenant.clear();
                earth.vc_patience += policy::COVENANT_FULFILLED_PATIENCE;
                covenant_closure = Some(CovenantClosure::Fulfilled(terms.clone()));
            } else if terms.is_due(turn) && terms.final_notice {
                covenant_penalty = terms.clawback_musd;
                earth.active_covenant.clear();
                earth.vc_patience = policy::vc_patience_after_exit(earth.vc_patience);
                covenant_closure = Some(CovenantClosure::AutoClawback(terms.clone()));
            } else {
                // 条款还在：把这一年的进度写回账本。
                earth.active_covenant = terms.render();
                if terms.is_due(turn) {
                    crisis = Some(review(CrisisTrigger::CovenantDue));
                } else if alarmed && !terms.final_notice {
                    crisis = Some(review(CrisisTrigger::VcAlarm));
                }
            }
        }
        CovenantView::Opaque(_) => {
            if alarmed {
                crisis = Some(CrisisPlan {
                    kind: CrisisKind::VcCovenantReview,
                    trigger: CrisisTrigger::VcAlarm,
                    stake_musd: policy::UNREADABLE_COVENANT_STAKE_MUSD,
                });
            }
        }
        CovenantView::None => {
            let deal = verdict
                .filter(|_| !scandal && before.vc_patience >= policy::VC_MIN_PATIENCE)
                .and_then(|v| policy::vc_deal(v.public_excitement));
            if let Some(deal) = deal {
                vc_funding = deal.amount_musd;
                let terms = CovenantTerms {
                    signed_turn: turn,
                    due_turn: turn + deal.window_turns,
                    target: deal.target,
                    progress: 0.0,
                    clawback_musd: deal.clawback_musd,
                    final_notice: false,
                    condition: None,
                };
                earth.active_covenant = terms.render();
                new_covenant = Some(terms);
            }
        }
    }
    // 没有对赌质询时，暴雷由议会接手：召开听证会。
    if crisis.is_none() && scandal {
        crisis = Some(CrisisPlan {
            kind: CrisisKind::GovHearing,
            trigger: CrisisTrigger::MediaScandal,
            stake_musd: policy::GOV_HEARING_STAKE_MUSD,
        });
    }

    // —— 承诺账本：到期的结账，新说的入账 ——
    let mut promises_closed = Vec::new();
    earth.promised_milestones = facts
        .promises
        .iter()
        .map(|entry| match entry {
            PromiseEntry::Tracked(record) if record.is_due(turn) => {
                let closed = PromiseRecord {
                    closed: Some((turn, record.judge(&facts.planet))),
                    ..record.clone()
                };
                promises_closed.push(closed.clone());
                closed.render()
            }
            PromiseEntry::Tracked(record) => record.render(),
            PromiseEntry::Opaque(line) => line.clone(),
        })
        .collect();
    let promises_made: Vec<PromiseMade> = new_promises
        .iter()
        .map(|promise| PromiseMade {
            record: PromiseRecord {
                made_turn: turn,
                due_turn: promise
                    .due_in_years
                    .map(|years| turn + years.clamp(1, MVP_TOTAL_TURNS)),
                claim_en: promise.claim_en.clone(),
                check: promise.check,
                closed: None,
            },
            quote_zh: promise.quote_zh.clone(),
        })
        .collect();
    earth
        .promised_milestones
        .extend(promises_made.iter().map(|made| made.record.render()));

    // —— 现金 ——
    let burn = before.burn_rate_musd;
    let pr_spend = if held_press_conference {
        policy::PR_EVENT_COST_MUSD
    } else {
        0.0
    };
    earth.cash_musd = before.cash_musd - burn - pr_spend + gov_grant + vc_funding + public_funding
        - covenant_penalty;

    earth.public_hype = policy::clamp_index(earth.public_hype);
    earth.hype_expectation = policy::clamp_index(earth.hype_expectation);
    earth.gov_trust = policy::clamp_index(earth.gov_trust);
    earth.vc_patience = policy::clamp_index(earth.vc_patience);

    let finance = FinanceReport {
        turn,
        cash_before_musd: before.cash_musd,
        burn_musd: burn,
        pr_spend_musd: pr_spend,
        gov_grant_musd: gov_grant,
        vc_funding_musd: vc_funding,
        public_funding_musd: public_funding,
        covenant_penalty_musd: covenant_penalty,
        cash_after_musd: earth.cash_musd,
        // 情绪值的变化按收进 0-100 之后的实际值报，和前后两张快照对得上。
        public_hype_delta: earth.public_hype - before.public_hype,
        hype_expectation_delta: earth.hype_expectation - before.hype_expectation,
        gov_trust_delta: earth.gov_trust - before.gov_trust,
        vc_patience_delta: earth.vc_patience - before.vc_patience,
    };

    TurnSettlement {
        earth,
        finance,
        scandal,
        team_conflict,
        new_covenant,
        covenant_closure,
        grant_block,
        promises_made,
        promises_closed,
        crisis,
    }
}

// ───────────────────────── 听证会 / 质询 ─────────────────────────

/// 一轮质询的裁定。
#[derive(Debug, Clone, PartialEq)]
pub struct HearingRuling {
    /// 这一轮折算出的拨款 / 宽限系数。
    pub multiplier: f64,
    /// 本场是否到此结束。
    pub concluded: bool,
    /// 结算后的地球快照；没结束时与传入的一致。
    pub earth: EarthSnapshot,
    /// 对赌质询：当场追回的金额。
    pub paid_musd: f64,
    /// 对赌质询：留在对赌里、等下次验收的筹码。
    pub remaining_musd: f64,
    /// 听证会：发放的拨款。
    pub granted_musd: f64,
    /// 对赌质询谈下来的新条款；撤资、条款读不出或本场没结束时为 `None`。
    pub covenant: Option<CovenantTerms>,
    /// ApexVC 是否撤资。
    pub vc_exit: bool,
    /// 生效的资本附加条件。
    pub condition: Option<CapitalCondition>,
}

/// 按 Jev 的打分裁定一轮质询。
///
/// 说服力够高当场接受、垫底当场翻脸；中间的分数换来一次追问，最后一轮必须了结。
/// 了结时按系数结算：对赌质询追回 `筹码 × (1 − 系数)`，剩下的留在条款里并下最后通牒；
/// 听证会发放 `筹码 × 系数` 的拨款。
pub fn rule_hearing(
    ctx: &CrisisContext,
    verdict: HearingJevVerdict,
    condition: Option<CapitalCondition>,
) -> HearingRuling {
    let multiplier = policy::grace(verdict.persuasiveness, verdict.honesty);
    let concluded = ctx.round >= ctx.max_rounds
        || verdict.persuasiveness >= policy::HEARING_ACCEPT_PERSUASIVENESS
        || verdict.persuasiveness <= policy::HEARING_REJECT_PERSUASIVENESS;
    let mut ruling = HearingRuling {
        multiplier,
        concluded,
        earth: ctx.earth.clone(),
        paid_musd: 0.0,
        remaining_musd: ctx.stake_musd,
        granted_musd: 0.0,
        covenant: None,
        vc_exit: false,
        condition: None,
    };
    if !concluded {
        return ruling;
    }

    let earth = &mut ruling.earth;
    match ctx.kind {
        CrisisKind::VcCovenantReview => {
            ruling.paid_musd = (ctx.stake_musd * (1.0 - multiplier)).round();
            ruling.remaining_musd = ctx.stake_musd - ruling.paid_musd;
            earth.cash_musd -= ruling.paid_musd;
            if ruling.remaining_musd <= 0.0 {
                // 全额追回：ApexVC 撤资，对赌作废。
                ruling.vc_exit = true;
                earth.active_covenant.clear();
                earth.vc_patience = policy::vc_patience_after_exit(earth.vc_patience);
            } else {
                ruling.condition = condition;
                let terms = policy::grace_terms(condition);
                earth.burn_rate_musd = (earth.burn_rate_musd - terms.burn_cut_musd)
                    .max(policy::MIN_BURN_RATE_MUSD.min(earth.burn_rate_musd));
                earth.vc_patience += policy::vc_patience_by_grace(multiplier);
                if let Some(old) = CovenantTerms::parse(&earth.active_covenant) {
                    let extended = ctx.turn + terms.extension_turns;
                    let renegotiated = CovenantTerms {
                        // 压缩工期可以把期限提前；其余条件只会顺延，不会缩短原期限。
                        due_turn: match condition {
                            Some(CapitalCondition::CompressTimeline) => extended,
                            _ => extended.max(old.due_turn),
                        },
                        clawback_musd: ruling.remaining_musd,
                        final_notice: true,
                        condition,
                        ..old
                    };
                    earth.active_covenant = renegotiated.render();
                    ruling.covenant = Some(renegotiated);
                }
            }
        }
        CrisisKind::GovHearing => {
            ruling.granted_musd = (ctx.stake_musd * multiplier).round();
            ruling.remaining_musd = 0.0;
            earth.cash_musd += ruling.granted_musd;
            earth.gov_trust += policy::GOV_TRUST_BY_HONESTY[policy::tier_index(verdict.honesty, 5)];
        }
    }
    earth.gov_trust = policy::clamp_index(earth.gov_trust);
    earth.vc_patience = policy::clamp_index(earth.vc_patience);
    ruling
}
