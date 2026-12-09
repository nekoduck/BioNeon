//! Code 自己读写的账本条目格式：承诺、对赌条款、核心记忆。
//!
//! 契约里这三样都是字符串（`EarthSnapshot::promised_milestones`、`active_covenant`
//! 和 `pinned_memories`）。期限倒计时和进度累计归 Code 管（Jev 不做日期比较，也不做加法），
//! 所以条目由 Code 按固定格式写入，再按同一格式读回。
//!
//! 条目一律是精简英文：它们会原样进入 Jev 的 state。给玩家看的中文由 `describe_zh` 现场渲染。
//! 格式不合的条目（别处手写进来的）原样当作上下文交给 AI，Code 不对它们做倒计时。

use contracts::{PlanetSnapshot, WorldEvent};

// ───────────────────────── 承诺 ─────────────────────────

/// 承诺可以拿来验收的行星读数（[`PlanetSnapshot`] 的字段）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlanetMetric {
    TempC,
    O2Pct,
    Ch4Pct,
    ToxinIdx,
    RadiationIdx,
    SoilFertility,
    NativeBiomass,
    Habitability,
}

impl PlanetMetric {
    pub const ALL: [Self; 8] = [
        Self::TempC,
        Self::O2Pct,
        Self::Ch4Pct,
        Self::ToxinIdx,
        Self::RadiationIdx,
        Self::SoilFertility,
        Self::NativeBiomass,
        Self::Habitability,
    ];

    /// 字段名：写进账本，也是 LLM 摘承诺时选的名字。
    pub fn key(self) -> &'static str {
        match self {
            Self::TempC => "temp_c",
            Self::O2Pct => "o2_pct",
            Self::Ch4Pct => "ch4_pct",
            Self::ToxinIdx => "toxin_idx",
            Self::RadiationIdx => "radiation_idx",
            Self::SoilFertility => "soil_fertility",
            Self::NativeBiomass => "native_biomass",
            Self::Habitability => "habitability",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|metric| metric.key() == key.trim())
    }

    /// 读数的英文说明：给摘承诺的 LLM 看。
    pub fn doc_en(self) -> &'static str {
        match self {
            Self::TempC => "mean surface temperature in degrees C",
            Self::O2Pct => "atmospheric oxygen in percent",
            Self::Ch4Pct => "atmospheric methane in percent",
            Self::ToxinIdx => "surface toxicity / acidity index, 0-100",
            Self::RadiationIdx => "surface radiation index, 0-100",
            Self::SoilFertility => "soil fertility index, 0-100",
            Self::NativeBiomass => "native microbial biomass",
            Self::Habitability => {
                "overall habitability index, 0-100 (80 means settlers can live there)"
            }
        }
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            Self::TempC => "气温",
            Self::O2Pct => "含氧量",
            Self::Ch4Pct => "甲烷浓度",
            Self::ToxinIdx => "毒性指数",
            Self::RadiationIdx => "辐射指数",
            Self::SoilFertility => "土壤肥力",
            Self::NativeBiomass => "本土菌群生物量",
            Self::Habitability => "宜居指数",
        }
    }

    pub fn read(self, planet: &PlanetSnapshot) -> f64 {
        match self {
            Self::TempC => planet.temp_c,
            Self::O2Pct => planet.o2_pct,
            Self::Ch4Pct => planet.ch4_pct,
            Self::ToxinIdx => planet.toxin_idx,
            Self::RadiationIdx => planet.radiation_idx,
            Self::SoilFertility => planet.soil_fertility,
            Self::NativeBiomass => planet.native_biomass,
            Self::Habitability => planet.habitability,
        }
    }

    /// 显示用的小数位。
    pub fn decimals(self) -> usize {
        match self {
            Self::O2Pct | Self::Ch4Pct => 2,
            _ => 1,
        }
    }

    /// 带单位的英文读数：`-50.0C`、`0.40%`、`12.0`。
    pub fn value_en(self, value: f64) -> String {
        let shown = format!("{value:.*}", self.decimals());
        match self {
            Self::TempC => format!("{shown}C"),
            Self::O2Pct | Self::Ch4Pct => format!("{shown}%"),
            _ => shown,
        }
    }

    /// 带单位的中文读数：`零下 50 度`、`0.4%`、`12 点`。
    pub fn value_zh(self, value: f64) -> String {
        let shown = trimmed(value, self.decimals());
        match self {
            Self::TempC if shown == "0" || shown == "-0" => "零度".to_owned(),
            Self::TempC if value < 0.0 => format!("零下 {} 度", trimmed(-value, 1)),
            Self::TempC => format!("零上 {shown} 度"),
            Self::O2Pct | Self::Ch4Pct => format!("{shown}%"),
            Self::NativeBiomass => format!("{shown} 个单位"),
            _ => format!("{shown} 点"),
        }
    }

    /// 能不能按“倍数”立目标：只有恒为非负的读数可以（“含氧量翻一番”）。气温可正可负，不行。
    fn allows_ratio(self) -> bool {
        self != Self::TempC
    }
}

/// 给定小数位的数字，去掉末尾多余的 0：14.0 → “14”，3.50 → “3.5”。
fn trimmed(value: f64, decimals: usize) -> String {
    let shown = format!("{value:.decimals$}");
    if shown.contains('.') {
        shown.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        shown
    }
}

/// 验收方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Comparison {
    AtLeast,
    AtMost,
}

impl Comparison {
    fn symbol(self) -> &'static str {
        match self {
            Self::AtLeast => ">=",
            Self::AtMost => "<=",
        }
    }

    fn symbol_zh(self) -> &'static str {
        match self {
            Self::AtLeast => "≥",
            Self::AtMost => "≤",
        }
    }
}

/// 一条承诺的验收标准：到期时某项读数要达到的阈值。由 Code 在承诺入账时定死。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PromiseCheck {
    pub metric: PlanetMetric,
    pub comparison: Comparison,
    pub threshold: f64,
}

/// LLM 摘承诺时给的目标写法：绝对下限 / 绝对上限 / 相对立下承诺时读数的倍数。
pub const TARGET_AT_LEAST: &str = "at_least";
pub const TARGET_AT_MOST: &str = "at_most";
pub const TARGET_TIMES: &str = "times";

impl PromiseCheck {
    /// 把 LLM 摘出的目标定成阈值。`baseline` 是立下承诺那一年的行星快照：“翻一番”按它算。
    /// 读数名、写法认不出，或数值不合理时为 `None`：这条承诺就只能到期后交给 AI 判断。
    pub fn from_target(
        metric: &str,
        target_kind: &str,
        target_value: f64,
        baseline: &PlanetSnapshot,
    ) -> Option<Self> {
        let metric = PlanetMetric::from_key(metric)?;
        if !target_value.is_finite() {
            return None;
        }
        let (comparison, threshold) = match target_kind.trim() {
            TARGET_AT_LEAST => (Comparison::AtLeast, target_value),
            TARGET_AT_MOST => (Comparison::AtMost, target_value),
            TARGET_TIMES if metric.allows_ratio() && target_value > 0.0 => {
                let threshold = metric.read(baseline) * target_value;
                if target_value >= 1.0 {
                    (Comparison::AtLeast, threshold)
                } else {
                    (Comparison::AtMost, threshold)
                }
            }
            _ => return None,
        };
        let decimals = i32::try_from(metric.decimals()).unwrap_or(2);
        let scale = 10f64.powi(decimals);
        Some(Self {
            metric,
            comparison,
            threshold: (threshold * scale).round() / scale,
        })
    }

    pub fn is_met(&self, planet: &PlanetSnapshot) -> bool {
        self.is_met_by(self.metric.read(planet))
    }

    /// `temp_c >= 0.0`
    pub fn render(&self) -> String {
        format!(
            "{} {} {:.*}",
            self.metric.key(),
            self.comparison.symbol(),
            self.metric.decimals(),
            self.threshold
        )
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split_whitespace();
        let metric = PlanetMetric::from_key(parts.next()?)?;
        let comparison = match parts.next()? {
            ">=" => Comparison::AtLeast,
            "<=" => Comparison::AtMost,
            _ => return None,
        };
        let threshold = parts.next()?.parse().ok()?;
        Some(Self {
            metric,
            comparison,
            threshold,
        })
    }

    /// 中文的验收标准：`气温 ≥ 零度`。
    pub fn target_zh(&self) -> String {
        format!(
            "{} {} {}",
            self.metric.name_zh(),
            self.comparison.symbol_zh(),
            self.metric.value_zh(self.threshold)
        )
    }

    /// 到期时读数对照承诺的中文半句：`气温只有零下 50 度，承诺的是不低于零度`。
    pub fn reading_zh(&self, value: f64) -> String {
        let name = self.metric.name_zh();
        let now = self.metric.value_zh(value);
        let target = self.metric.value_zh(self.threshold);
        match (self.comparison, self.is_met_by(value)) {
            (Comparison::AtLeast, false) => format!("{name}只有{now}，承诺的是不低于{target}"),
            (Comparison::AtMost, false) => format!("{name}还在{now}，承诺的是不高于{target}"),
            (Comparison::AtLeast, true) => format!("{name}已到{now}，不低于承诺的{target}"),
            (Comparison::AtMost, true) => format!("{name}已降到{now}，不高于承诺的{target}"),
        }
    }

    fn is_met_by(&self, value: f64) -> bool {
        match self.comparison {
            Comparison::AtLeast => value >= self.threshold,
            Comparison::AtMost => value <= self.threshold,
        }
    }
}

/// 承诺到期时的结论：由 Code 拿验收标准对照当年的行星快照得出。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PromiseOutcome {
    /// 读数达标。
    Kept,
    /// 读数没达标。
    Missed,
    /// 承诺没有可以对照的读数（“让星球明显升温”）：Code 判不了，交给 AI 读数据判断。
    Unchecked,
}

impl PromiseOutcome {
    pub fn name(self) -> &'static str {
        match self {
            Self::Kept => "kept",
            Self::Missed => "missed",
            Self::Unchecked => "unchecked",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        [Self::Kept, Self::Missed, Self::Unchecked]
            .into_iter()
            .find(|outcome| outcome.name() == name)
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            Self::Kept => "兑现",
            Self::Missed => "落空",
            Self::Unchecked => "无法按读数核对",
        }
    }
}

/// 承诺账本里的一条：
/// `Promised at turn 1: raise the surface temperature above 0C by turn 4 [check: temp_c >= 0.0]`，
/// 到期结账后再跟上 ` (came due at turn 4: missed)`。
#[derive(Debug, Clone, PartialEq)]
pub struct PromiseRecord {
    pub made_turn: u32,
    /// 到期回合；没给期限的承诺为 `None`。
    pub due_turn: Option<u32>,
    pub claim_en: String,
    /// 验收标准；承诺不涉及行星读数时为 `None`。
    pub check: Option<PromiseCheck>,
    /// 到期结账：（回合，结论）；还没到期为 `None`。结过账的承诺不再触发翻旧账。
    pub closed: Option<(u32, PromiseOutcome)>,
}

const PROMISE_PREFIX: &str = "Promised at turn ";
const PROMISE_DUE: &str = " by turn ";
const PROMISE_NO_DEADLINE: &str = " (no deadline)";
const PROMISE_CHECK: &str = " [check: ";
const PROMISE_CLOSED: &str = " (came due at turn ";

impl PromiseRecord {
    pub fn render(&self) -> String {
        let deadline = match self.due_turn {
            Some(due) => format!("{PROMISE_DUE}{due}"),
            None => PROMISE_NO_DEADLINE.to_owned(),
        };
        let check = match &self.check {
            Some(check) => format!("{PROMISE_CHECK}{}]", check.render()),
            None => String::new(),
        };
        let closed = match self.closed {
            Some((turn, outcome)) => format!("{PROMISE_CLOSED}{turn}: {})", outcome.name()),
            None => String::new(),
        };
        format!(
            "{PROMISE_PREFIX}{}: {}{deadline}{check}{closed}",
            self.made_turn, self.claim_en
        )
    }

    pub fn parse(line: &str) -> Option<Self> {
        let rest = line.strip_prefix(PROMISE_PREFIX)?;
        let (made, rest) = rest.split_once(": ")?;
        let made_turn = made.parse().ok()?;
        let (rest, closed) = match rest.rsplit_once(PROMISE_CLOSED) {
            Some((head, tail)) => {
                let tail = tail.strip_suffix(')')?;
                let (turn, outcome) = match tail.split_once(": ") {
                    Some((turn, outcome)) => (turn, PromiseOutcome::from_name(outcome)?),
                    None => (tail, PromiseOutcome::Unchecked),
                };
                (head, Some((turn.parse().ok()?, outcome)))
            }
            None => (rest, None),
        };
        let (rest, check) = match rest
            .strip_suffix(']')
            .and_then(|r| r.rsplit_once(PROMISE_CHECK))
        {
            Some((head, check)) => (head, Some(PromiseCheck::parse(check)?)),
            None => (rest, None),
        };
        let (claim, due_turn) = match rest.strip_suffix(PROMISE_NO_DEADLINE) {
            Some(claim) => (claim, None),
            None => {
                let (claim, due) = rest.rsplit_once(PROMISE_DUE)?;
                (claim, Some(due.parse().ok()?))
            }
        };
        Some(Self {
            made_turn,
            due_turn,
            claim_en: claim.to_owned(),
            check,
            closed,
        })
    }

    /// 还没结账、期限已到。
    pub fn is_due(&self, turn: u32) -> bool {
        self.closed.is_none() && self.due_turn.is_some_and(|due| turn >= due)
    }

    /// 到期结论：有验收标准就对照快照，没有就交给 AI。
    pub fn judge(&self, planet: &PlanetSnapshot) -> PromiseOutcome {
        match &self.check {
            Some(check) if check.is_met(planet) => PromiseOutcome::Kept,
            Some(_) => PromiseOutcome::Missed,
            None => PromiseOutcome::Unchecked,
        }
    }

    /// 验收标准的英文短语：` [target: temp_c >= 0.0]`；没有标准时为空。
    fn target_en(&self) -> String {
        match &self.check {
            Some(check) => format!(" [target: {}]", check.render()),
            None => String::new(),
        }
    }

    /// 给 Jev 看的一行：期限状态由 Code 先比好。
    pub fn brief_en(&self, turn: u32) -> String {
        let status = match (self.closed, self.due_turn) {
            (Some((closed, outcome)), _) => {
                format!("came due at turn {closed}: {}", outcome.name())
            }
            (None, None) => "no deadline".to_owned(),
            (None, Some(due)) if turn >= due => "due now".to_owned(),
            (None, Some(due)) => format!("due in {} turn(s)", due - turn),
        };
        format!(
            "made at turn {} ({status}): {}{}",
            self.made_turn,
            self.claim_en,
            self.target_en()
        )
    }

    /// 本回合到期的这条承诺给 AI 看的一行：结论由 Code 对照读数先判好。
    /// `made at turn 1: raise the surface temperature above 0C; target temp_c >= 0.0, reading now
    /// -50.0C: MISSED`。
    pub fn due_brief_en(&self, planet: &PlanetSnapshot) -> String {
        let verdict = match &self.check {
            Some(check) => format!(
                "target {}, reading now {}: {}",
                check.render(),
                check.metric.value_en(check.metric.read(planet)),
                self.judge(planet).name().to_uppercase()
            ),
            None => DUE_UNCHECKED.to_owned(),
        };
        format!(
            "{DUE_PREFIX}{}: {}; {verdict}",
            self.made_turn, self.claim_en
        )
    }
}

const DUE_PREFIX: &str = "made at turn ";
const DUE_TARGET: &str = "; target ";
const DUE_UNCHECKED: &str = "no planetary reading measures it; judge it from this year's data";

/// [`PromiseRecord::due_brief_en`] 读回来的样子：剧本 AI 按它写戏。
#[derive(Debug, Clone, PartialEq)]
pub struct DueBrief {
    pub made_turn: u32,
    pub claim_en: String,
    /// 验收标准和到期时的读数；承诺不涉及行星读数时为 `None`。
    pub reading: Option<(PromiseCheck, f64)>,
    pub outcome: PromiseOutcome,
}

impl DueBrief {
    pub fn parse(entry: &str) -> Option<Self> {
        let rest = entry.trim().strip_prefix(DUE_PREFIX)?;
        let (turn, rest) = rest.split_once(": ")?;
        let (claim, reading, outcome) = match rest.rsplit_once(DUE_TARGET) {
            Some((claim, target)) => {
                let (check, rest) = target.split_once(", reading now ")?;
                let check = PromiseCheck::parse(check)?;
                let (value, outcome) = rest.rsplit_once(": ")?;
                let value: f64 = value.trim_end_matches(['C', '%']).parse().ok()?;
                (
                    claim,
                    Some((check, value)),
                    PromiseOutcome::from_name(&outcome.to_lowercase())?,
                )
            }
            None => {
                let claim = rest.strip_suffix(DUE_UNCHECKED)?.strip_suffix("; ")?;
                (claim, None, PromiseOutcome::Unchecked)
            }
        };
        Some(Self {
            made_turn: turn.parse().ok()?,
            claim_en: claim.to_owned(),
            reading,
            outcome,
        })
    }
}

/// 承诺事件的英文事实。原话跟在后面：它经记忆裁剪进入核心记忆，供日后原样引用。
pub fn promise_fact_en(claim_en: &str, due_turn: Option<u32>, quote_zh: &str) -> String {
    let deadline = match due_turn {
        Some(due) => format!("{PROMISE_DUE}{due}"),
        None => String::new(),
    };
    format!("{PROMISE_MEMORY_MARK}{claim_en}{deadline}.{PROMISE_QUOTE_MARK}{quote_zh}{QUOTE_CLOSE}")
}

const PROMISE_MEMORY_MARK: &str = "The chief engineer publicly promised to ";
const PROMISE_QUOTE_MARK: &str = " Original words: “";
const QUOTE_CLOSE: char = '”';

/// 核心记忆里的一条承诺：哪一回合说的、何时到期、原话是什么。
#[derive(Debug, Clone, PartialEq)]
pub struct PromiseMemory {
    pub made_turn: u32,
    pub due_turn: Option<u32>,
    pub quote_zh: String,
}

impl PromiseMemory {
    /// 从一条核心记忆里读出承诺；这条记忆不是承诺时为 `None`。
    pub fn parse(memory: &str) -> Option<Self> {
        let (made_turn, fact) = split_memory_line(memory)?;
        let rest = fact.strip_prefix(PROMISE_MEMORY_MARK)?;
        let (claim, quote) = rest.split_once(PROMISE_QUOTE_MARK)?;
        let quote_zh = quote.strip_suffix(QUOTE_CLOSE)?.to_owned();
        let due_turn = claim
            .trim_end_matches('.')
            .rsplit_once(PROMISE_DUE)
            .and_then(|(_, due)| due.parse().ok());
        Some(Self {
            made_turn,
            due_turn,
            quote_zh,
        })
    }

    /// 在核心记忆里找某条账本承诺对应的原话。
    pub fn find(memories: &[String], promise: &PromiseRecord) -> Option<Self> {
        memories
            .iter()
            .filter_map(|memory| Self::parse(memory))
            .find(|memory| {
                memory.made_turn == promise.made_turn && memory.due_turn == promise.due_turn
            })
    }
}

/// 一条核心记忆（或事件事实）里给 Jev 看的部分：去掉承诺后面跟着的中文原话，Jev 只读英文。
pub fn without_quote(text: &str) -> &str {
    match text.split_once(PROMISE_QUOTE_MARK) {
        Some((head, _)) => head,
        None => text,
    }
}

/// 一条承诺原话给 LLM 看的样子：`T1: “原话”`。
pub fn quote_line(made_turn: u32, quote_zh: &str) -> String {
    format!("T{made_turn}: “{quote_zh}{QUOTE_CLOSE}")
}

/// 读回 [`quote_line`]：（立下承诺的回合, 原话）。
pub fn parse_quote_line(line: &str) -> Option<(u32, &str)> {
    let (turn, quote) = line.trim().strip_prefix('T')?.split_once(": “")?;
    Some((turn.parse().ok()?, quote.strip_suffix(QUOTE_CLOSE)?))
}

// ───────────────────────── 核心记忆 ─────────────────────────

/// 一个事件进入核心记忆后的样子：`T1: <英文事实>`。
pub fn memory_line(event: &WorldEvent) -> String {
    format!("T{}: {}", event.turn, event.fact_en)
}

/// 把核心记忆拆成（回合, 英文事实）；不是 `T<回合>: ` 开头的为 `None`。
pub fn split_memory_line(memory: &str) -> Option<(u32, &str)> {
    let (turn, fact) = memory.strip_prefix('T')?.split_once(": ")?;
    Some((turn.parse().ok()?, fact))
}

// ───────────────────────── 对赌条款 ─────────────────────────

/// 资本附加条件（Jev Choice）：ApexVC 同意宽限时开出的价码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CapitalCondition {
    /// 压缩工期。
    CompressTimeline,
    /// 塞入商业菌株。
    CommercialStrain,
    /// 裁员。
    Layoffs,
}

impl CapitalCondition {
    pub const ALL: [Self; 3] = [
        Self::CompressTimeline,
        Self::CommercialStrain,
        Self::Layoffs,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::CompressTimeline => "compress_timeline",
            Self::CommercialStrain => "commercial_strain",
            Self::Layoffs => "layoffs",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|condition| condition.name() == name)
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            Self::CompressTimeline => "压缩工期",
            Self::CommercialStrain => "塞入商业菌株",
            Self::Layoffs => "裁员",
        }
    }
}

/// ApexVC 的对赌条款。指标是“签署以来宜居指数的累计提升”：
/// 接口每年只给变化量，累计值是 Code 能自己加出来的。
///
/// 账本里的样子：
/// `ApexVC covenant signed at turn 1: habitability +8.0 by turn 4; progress -3.5; clawback 150 M$`，
/// 质询后再加 `; final notice (compress_timeline)`。
#[derive(Debug, Clone, PartialEq)]
pub struct CovenantTerms {
    pub signed_turn: u32,
    pub due_turn: u32,
    /// 要求的宜居指数累计提升。
    pub target: f64,
    /// 签署以来已完成的累计提升。
    pub progress: f64,
    /// 违约时追回的金额（百万美元）。
    pub clawback_musd: f64,
    /// 已经质询过一次、下了最后通牒：再到期不开会，直接扣款。
    pub final_notice: bool,
    /// 最后通牒附带的资本条件。
    pub condition: Option<CapitalCondition>,
}

/// 对赌进度相对工期的快慢。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CovenantPace {
    /// 已达标。
    Met,
    /// 跟得上工期。
    OnTrack,
    /// 落后于工期。
    Behind,
}

impl CovenantPace {
    pub fn name(self) -> &'static str {
        match self {
            Self::Met => "met",
            Self::OnTrack => "on_track",
            Self::Behind => "behind",
        }
    }
}

const COVENANT_PREFIX: &str = "ApexVC covenant signed at turn ";
const COVENANT_FINAL: &str = "; final notice";

impl CovenantTerms {
    pub fn render(&self) -> String {
        let mut line = format!(
            "{COVENANT_PREFIX}{}: habitability {} by turn {}; progress {}; clawback {:.0} M$",
            self.signed_turn,
            signed(self.target),
            self.due_turn,
            signed(self.progress),
            self.clawback_musd,
        );
        if self.final_notice {
            line.push_str(COVENANT_FINAL);
            if let Some(condition) = self.condition {
                line.push_str(&format!(" ({})", condition.name()));
            }
        }
        line
    }

    pub fn parse(line: &str) -> Option<Self> {
        let rest = line.strip_prefix(COVENANT_PREFIX)?;
        let (signed_turn, rest) = rest.split_once(": habitability ")?;
        let (target, rest) = rest.split_once(" by turn ")?;
        let (due_turn, rest) = rest.split_once("; progress ")?;
        let (progress, rest) = rest.split_once("; clawback ")?;
        let (clawback, rest) = rest.split_once(" M$")?;
        let (final_notice, condition) = match rest.strip_prefix(COVENANT_FINAL) {
            None if rest.is_empty() => (false, None),
            None => return None,
            Some("") => (true, None),
            Some(tail) => {
                let name = tail.strip_prefix(" (")?.strip_suffix(')')?;
                (true, Some(CapitalCondition::from_name(name)?))
            }
        };
        Some(Self {
            signed_turn: signed_turn.parse().ok()?,
            due_turn: due_turn.parse().ok()?,
            target: target.parse().ok()?,
            progress: progress.parse().ok()?,
            clawback_musd: clawback.parse().ok()?,
            final_notice,
            condition,
        })
    }

    pub fn is_met(&self) -> bool {
        self.progress >= self.target
    }

    pub fn is_due(&self, turn: u32) -> bool {
        turn >= self.due_turn
    }

    pub fn turns_left(&self, turn: u32) -> u32 {
        self.due_turn.saturating_sub(turn)
    }

    /// 进度相对工期的快慢：把目标按工期均摊，完成了应得份额的 `on_track_share` 就算跟得上。
    pub fn pace(&self, turn: u32, on_track_share: f64) -> CovenantPace {
        if self.is_met() {
            return CovenantPace::Met;
        }
        let window = self.due_turn.saturating_sub(self.signed_turn).max(1);
        let elapsed = turn.saturating_sub(self.signed_turn).min(window);
        let expected = self.target * f64::from(elapsed) / f64::from(window);
        if self.progress >= expected * on_track_share {
            CovenantPace::OnTrack
        } else {
            CovenantPace::Behind
        }
    }

    /// 给 Jev 看的一行。
    pub fn brief_en(&self, turn: u32, pace: CovenantPace) -> String {
        let deadline = if self.is_due(turn) {
            "deadline reached this turn".to_owned()
        } else {
            format!("{} turn(s) left", self.turns_left(turn))
        };
        let notice = if self.final_notice {
            "; already under final notice"
        } else {
            ""
        };
        format!(
            "ApexVC requires cumulative habitability {} by turn {}; progress so far {}; \
             {deadline}; pace {}; {:.0} M$ clawback at stake{notice}",
            signed(self.target),
            self.due_turn,
            signed(self.progress),
            pace.name(),
            self.clawback_musd,
        )
    }

    /// 给玩家看的中文条款。
    pub fn describe_zh(&self) -> String {
        let notice = match (self.final_notice, self.condition) {
            (false, _) => String::new(),
            (true, None) => "；最后通牒".to_owned(),
            (true, Some(condition)) => format!("；最后通牒，附加条件：{}", condition.name_zh()),
        };
        format!(
            "ApexVC 对赌（第 {} 回合签署）：第 {} 回合前宜居指数累计 {}，目前 {}；违约追回 {:.0} M$",
            self.signed_turn,
            self.due_turn,
            signed(self.target),
            signed(self.progress),
            self.clawback_musd,
        ) + &notice
    }
}

/// 带符号的一位小数；绝对值不到 0.05 的按 +0.0 写，免得出现 -0.0。
pub fn signed(value: f64) -> String {
    if value.abs() < 0.05 {
        "+0.0".to_owned()
    } else {
        format!("{value:+.1}")
    }
}
