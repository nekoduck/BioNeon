//! Code 落点规则：路由阈值、Jev 档位 → 账本数值的阶梯表、对赌与质询的固定条款。
//!
//! Jev 只给概率和档位，LLM 只写台词。钱和情绪值最终动多少，由这里写死的表决定：
//! 发布会说得再漂亮，也只能通过 Jev 的档位去查表，改不了表本身。

use crate::ledger::CapitalCondition;

// ───────────────────────── 路由阈值 ─────────────────────────

/// `media_scandal_triggered` 超过它：媒体暴雷。
pub const SCANDAL_THRESHOLD: f64 = 0.6;
/// `vc_alarm_triggered` 超过它：ApexVC 不等对赌到期，直接发起紧急质询。
pub const VC_ALARM_THRESHOLD: f64 = 0.6;
/// `gov_grant_approved` 超过它：政府科研局批准当年拨款。
pub const GOV_GRANT_THRESHOLD: f64 = 0.5;
/// `team_conflict` 超过它：科学家的反应升级成内部邮件 / 辞职威胁。
pub const TEAM_CONFLICT_THRESHOLD: f64 = 0.6;
/// 记忆裁剪：留存概率超过它的事件进入核心记忆。
pub const MEMORY_KEEP_THRESHOLD: f64 = 0.5;
/// 这一年的事件，记忆权重到这条线才写进 state（冰球、解冻、越过胜利线、突变、灭绝、商业菌株
/// 搭车都在线上；发射、着陆、大气读数这些日常记录不在）。
pub const THIS_YEAR_EVENT_WEIGHT: f64 = 0.5;

// ───────────────────────── 事实归类的线 ─────────────────────────
//
// Code 先把这一年归好类，写进 Jev 的 state（`year_data` / `expectation_level` / `credibility` /
// `native_life`）：Jev 不做数值比较，“气温掉 6 度算受挫还是灾年”由这里的线说了算。

/// 灾年：宜居指数、工程菌生物量（%）、气温任一项一年跌到这条线以下。
pub const DISASTER_HABITABILITY: f64 = -3.0;
pub const DISASTER_ENGINEERED_PCT: f64 = -35.0;
pub const DISASTER_TEMP_C: f64 = -10.0;
/// 受挫。
pub const SETBACK_HABITABILITY: f64 = -0.5;
pub const SETBACK_ENGINEERED_PCT: f64 = -15.0;
pub const SETBACK_TEMP_C: f64 = -4.0;
/// 突破：宜居指数、气温、含氧量任一项一年涨过这条线（且没有坏消息）。
pub const BREAKTHROUGH_HABITABILITY: f64 = 5.0;
pub const BREAKTHROUGH_TEMP_C: f64 = 10.0;
pub const BREAKTHROUGH_O2: f64 = 3.0;
/// 进展。
pub const PROGRESS_HABITABILITY: f64 = 1.5;
pub const PROGRESS_TEMP_C: f64 = 4.0;
pub const PROGRESS_O2: f64 = 1.0;
/// 本土菌群一年减少这么多：本土生命在崩溃。
pub const NATIVE_CRASH: f64 = -3.0;
/// 心理预期到这一档算“被吹起来了”，到下一档算“泡沫”。
pub const INFLATED_EXPECTATION: f64 = 50.0;
pub const BUBBLE_EXPECTATION: f64 = 75.0;
/// 政府信任掉到这个数以下：项目在公众眼里已经“有前科”，再吹也没人信。
pub const BURNED_GOV_TRUST: f64 = 15.0;

// ───────────────────────── 回合结算 ─────────────────────────

/// 开一场发布会的固定花费（百万美元）。不开发布会不花这笔钱。
pub const PR_EVENT_COST_MUSD: f64 = 10.0;

/// 公众兴奋度（1-10）→ 公众热度增减。
pub const HYPE_BY_EXCITEMENT: [f64; 10] =
    [-12.0, -9.0, -6.0, -3.0, 0.0, 4.0, 8.0, 12.0, 16.0, 20.0];
/// 公众兴奋度（1-10）→ 公众众筹进账（百万美元）。
pub const CROWDFUND_BY_EXCITEMENT: [f64; 10] =
    [0.0, 0.0, 0.0, 0.0, 0.0, 10.0, 20.0, 35.0, 50.0, 70.0];
/// 画饼指数（1-10）→ 心理预期增减：老实说话会把预期往下带，画饼把它往上推。
pub const EXPECTATION_BY_GAP: [f64; 10] = [-6.0, -3.0, 0.0, 4.0, 8.0, 12.0, 16.0, 20.0, 24.0, 28.0];
/// 画饼指数（1-10）→ 政府信任增减：评审读的是原始数据，不是通稿。
/// 没开发布会的年份只扣不加：沉默换不来信任。
pub const GOV_TRUST_BY_GAP: [f64; 10] = [5.0, 3.0, 1.0, -1.0, -3.0, -5.0, -7.0, -9.0, -11.0, -13.0];

/// 暴雷当年的公众热度变化（取代兴奋度查表的结果）。
pub const SCANDAL_HYPE_CRASH: f64 = -35.0;
/// 暴雷当年追加的政府信任变化：政府极度厌恶丑闻。
pub const SCANDAL_GOV_TRUST_CRASH: f64 = -30.0;

/// 这一年结算后的公众热度低于它时，批下来的拨款也会被议会搁置：没有选民关心的项目排不进预算。
pub const GRANT_MIN_PUBLIC_HYPE: f64 = 20.0;
/// 政府信任（结算前）→ 当年拨款额（百万美元）。从高到低查，第一档够得上的生效；都够不上就没有拨款。
pub const GRANT_BY_TRUST: [(f64, f64); 3] = [(75.0, 80.0), (55.0, 60.0), (35.0, 40.0)];

/// 政府信任对应的拨款额；信任太低时为 `None`。
pub fn grant_by_trust(gov_trust: f64) -> Option<f64> {
    GRANT_BY_TRUST
        .iter()
        .find(|(floor, _)| gov_trust >= *floor)
        .map(|(_, amount)| *amount)
}

// ───────────────────────── ApexVC 注资与对赌 ─────────────────────────

/// ApexVC 追着热度投：公众兴奋度到了这一档才会注资。
pub const VC_MIN_EXCITEMENT: u8 = 8;
/// VC 耐心低于它时不再注资。
pub const VC_MIN_PATIENCE: f64 = 40.0;

/// 一笔注资的条款：钱来得快，但每一笔都带对赌。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VcDeal {
    /// 注资额（百万美元）。
    pub amount_musd: f64,
    /// 对赌要求的宜居指数累计提升。
    pub target: f64,
    /// 对赌工期（回合）。
    pub window_turns: u32,
    /// 违约追回额（百万美元）：本金加 25% 罚息。
    pub clawback_musd: f64,
}

/// 公众兴奋度 8 / 9 / 10 档对应的注资条款。
pub const VC_DEALS: [VcDeal; 3] = [
    VcDeal {
        amount_musd: 120.0,
        target: 8.0,
        window_turns: 3,
        clawback_musd: 150.0,
    },
    VcDeal {
        amount_musd: 160.0,
        target: 10.0,
        window_turns: 3,
        clawback_musd: 200.0,
    },
    VcDeal {
        amount_musd: 200.0,
        target: 12.0,
        window_turns: 3,
        clawback_musd: 250.0,
    },
];

/// 公众兴奋度对应的注资条款；热度不够时为 `None`。
pub fn vc_deal(public_excitement: u8) -> Option<VcDeal> {
    let offset = public_excitement.checked_sub(VC_MIN_EXCITEMENT)?;
    VC_DEALS.get(usize::from(offset)).copied()
}

/// 对赌进度完成了“按工期均摊应得份额”的这个比例，就算跟得上工期。
pub const COVENANT_ON_TRACK_SHARE: f64 = 0.75;
/// 账本里的对赌条款不是 Code 写的格式、读不出金额时，质询的默认筹码（百万美元）。
pub const UNREADABLE_COVENANT_STAKE_MUSD: f64 = 100.0;

/// VC 警报概率 → VC 耐心增减：从高到低查，第一档够得上的生效。
pub const VC_PATIENCE_BY_ALARM: [(f64, f64); 3] = [(0.6, -15.0), (0.3, -6.0), (0.0, 3.0)];
/// 对赌达标解除：VC 耐心回升。
pub const COVENANT_FULFILLED_PATIENCE: f64 = 15.0;
/// ApexVC 撤资（质询后全额追回，或最后通牒到期自动扣款）：VC 耐心大跌。
pub const COVENANT_EXIT_PATIENCE: f64 = -30.0;
/// 撤资之后 VC 耐心最多剩这么多，低于注资线 `VC_MIN_PATIENCE`：刚撕破脸的投资人不会下一回合
/// 又回来签新的对赌。平稳的回合每回合回 3 点，最快也要到撤资后的第 6 个回合才重新够得上注资线。
pub const COVENANT_EXIT_PATIENCE_CEILING: f64 = 25.0;

/// 撤资之后的 VC 耐心。
pub fn vc_patience_after_exit(vc_patience: f64) -> f64 {
    (vc_patience + COVENANT_EXIT_PATIENCE).min(COVENANT_EXIT_PATIENCE_CEILING)
}

pub fn vc_patience_by_alarm(vc_alarm: f64) -> f64 {
    VC_PATIENCE_BY_ALARM
        .iter()
        .find(|(floor, _)| vc_alarm >= *floor)
        .map_or(0.0, |(_, delta)| *delta)
}

// ───────────────────────── 听证会 / 质询 ─────────────────────────

/// 一场质询最多几轮。
pub const HEARING_MAX_ROUNDS: u8 = 2;
/// 说服力不低于它：质询方当场接受，不再追问。
pub const HEARING_ACCEPT_PERSUASIVENESS: u8 = 4;
/// 说服力不高于它：质询方当场翻脸，不再追问。
pub const HEARING_REJECT_PERSUASIVENESS: u8 = 1;

/// 说服力（行，1-5）× 诚实度（列，1-5）→ 拨款 / 宽限系数。
///
/// 靠忽悠（诚实度低）最多谈下一半；说服力垫底时，再诚实也只能留下一点。
pub const GRACE_TABLE: [[f64; 5]; 5] = [
    [0.0, 0.0, 0.0, 0.1, 0.2],
    [0.0, 0.1, 0.2, 0.3, 0.4],
    [0.2, 0.3, 0.5, 0.6, 0.7],
    [0.3, 0.5, 0.7, 0.8, 0.9],
    [0.4, 0.6, 0.8, 0.9, 1.0],
];

pub fn grace(persuasiveness: u8, honesty: u8) -> f64 {
    GRACE_TABLE[tier_index(persuasiveness, 5)][tier_index(honesty, 5)]
}

/// 听证会上被冻结待议的当年续拨款（百万美元）。
pub const GOV_HEARING_STAKE_MUSD: f64 = 60.0;
/// 听证会诚实度（1-5）→ 政府信任增减。
pub const GOV_TRUST_BY_HONESTY: [f64; 5] = [-10.0, -5.0, 0.0, 8.0, 15.0];

/// 对赌质询谈下来的宽限系数 → VC 耐心增减：从高到低查。全额追回（系数 0）另按撤资处理。
pub const VC_PATIENCE_BY_GRACE: [(f64, f64); 3] = [(0.8, 10.0), (0.5, 0.0), (0.0, -10.0)];

pub fn vc_patience_by_grace(multiplier: f64) -> f64 {
    VC_PATIENCE_BY_GRACE
        .iter()
        .find(|(floor, _)| multiplier >= *floor)
        .map_or(0.0, |(_, delta)| *delta)
}

/// 宽限的价码：验收期限顺延到质询之后第几回合，固定开销削减多少。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GraceTerms {
    pub extension_turns: u32,
    pub burn_cut_musd: f64,
}

/// 资本附加条件对应的宽限条款。
pub fn grace_terms(condition: Option<CapitalCondition>) -> GraceTerms {
    match condition {
        // 压缩工期：只多给 1 回合。
        Some(CapitalCondition::CompressTimeline) => GraceTerms {
            extension_turns: 1,
            burn_cut_musd: 0.0,
        },
        // 裁员：多给 2 回合，固定开销每回合砍 8。
        Some(CapitalCondition::Layoffs) => GraceTerms {
            extension_turns: 2,
            burn_cut_musd: 8.0,
        },
        // 塞入商业菌株 / 没有附加条件：多给 2 回合。
        Some(CapitalCondition::CommercialStrain) | None => GraceTerms {
            extension_turns: 2,
            burn_cut_musd: 0.0,
        },
    }
}

/// 裁员能把固定开销压到的下限（百万美元 / 回合）。
pub const MIN_BURN_RATE_MUSD: f64 = 20.0;

// ───────────────────────── 通用 ─────────────────────────

/// 档位（从 1 开始）→ 表下标；越界的档位收到表的两端。
pub fn tier_index(tier: u8, levels: u8) -> usize {
    usize::from(tier.clamp(1, levels) - 1)
}

/// 0-100 的指数（热度、预期、信任、耐心）收进区间。
pub fn clamp_index(value: f64) -> f64 {
    value.clamp(0.0, 100.0)
}
