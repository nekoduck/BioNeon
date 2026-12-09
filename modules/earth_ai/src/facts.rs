//! 回合结算前由 Code 先算好的事实（“先算后判”）：这一年星球的变化量、地球账本现状、
//! 承诺的到期情况、对赌的累计进度。Jev 读这些事实作判断，不负责加减和日期比较。
//!
//! 接口同时给了这一年结算后的行星快照（`PlanetSnapshot`）和当年的变化量（`PlanetDelta`）：
//! 事实里既有“变了多少”，也有“现在是多少”；到期的承诺由 Code 拿快照核对兑没兑现。

use contracts::{EarthSnapshot, PlanetDelta, PlanetSnapshot, SourceModule, WorldEvent};

use crate::ledger::{
    self, CovenantPace, CovenantTerms, PlanetMetric, PromiseMemory, PromiseOutcome, PromiseRecord,
};
use crate::policy;
use crate::ports::AiState;
use crate::prompts::keys;

/// 承诺账本里的一条。
#[derive(Debug, Clone, PartialEq)]
pub enum PromiseEntry {
    /// Code 写的格式，读得出期限。
    Tracked(PromiseRecord),
    /// 别处手写的条目：原样交给 AI，不做倒计时。
    Opaque(String),
}

/// 当前的对赌条款。
#[derive(Debug, Clone, PartialEq)]
pub enum CovenantView {
    None,
    /// Code 写的格式；进度已经计入这一年的宜居指数变化。
    Tracked(CovenantTerms),
    /// 别处手写的条款：原样交给 AI，不做倒计时。
    Opaque(String),
}

/// 这一年数据的好坏，由 Code 按 `policy` 里的线归类。坏消息优先：气温暴跌的年份，含氧量涨了也是灾年。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum YearTrend {
    Breakthrough,
    Progress,
    Flat,
    Setback,
    Disaster,
}

impl YearTrend {
    pub fn classify(
        temp_change_c: f64,
        o2_change: f64,
        habitability_change: f64,
        engineered_pct: f64,
    ) -> Self {
        if habitability_change <= policy::DISASTER_HABITABILITY
            || engineered_pct <= policy::DISASTER_ENGINEERED_PCT
            || temp_change_c <= policy::DISASTER_TEMP_C
        {
            Self::Disaster
        } else if habitability_change <= policy::SETBACK_HABITABILITY
            || engineered_pct <= policy::SETBACK_ENGINEERED_PCT
            || temp_change_c <= policy::SETBACK_TEMP_C
        {
            Self::Setback
        } else if habitability_change >= policy::BREAKTHROUGH_HABITABILITY
            || temp_change_c >= policy::BREAKTHROUGH_TEMP_C
            || o2_change >= policy::BREAKTHROUGH_O2
        {
            Self::Breakthrough
        } else if habitability_change >= policy::PROGRESS_HABITABILITY
            || temp_change_c >= policy::PROGRESS_TEMP_C
            || o2_change >= policy::PROGRESS_O2
        {
            Self::Progress
        } else {
            Self::Flat
        }
    }

    /// 查表用的下标：从最好到最坏。
    pub fn index(self) -> usize {
        match self {
            Self::Breakthrough => 0,
            Self::Progress => 1,
            Self::Flat => 2,
            Self::Setback => 3,
            Self::Disaster => 4,
        }
    }

    pub fn is_good(self) -> bool {
        matches!(self, Self::Breakthrough | Self::Progress)
    }

    pub fn is_bad(self) -> bool {
        matches!(self, Self::Setback | Self::Disaster)
    }

    /// 写进 state 的英文标签。
    pub fn name(self) -> &'static str {
        match self {
            Self::Breakthrough => "breakthrough",
            Self::Progress => "progress",
            Self::Flat => "flat",
            Self::Setback => "setback",
            Self::Disaster => "disaster",
        }
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            Self::Breakthrough => "突破",
            Self::Progress => "进展",
            Self::Flat => "持平",
            Self::Setback => "受挫",
            Self::Disaster => "灾年",
        }
    }
}

/// 心理预期被吹到了哪一档。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExpectationLevel {
    Low,
    Inflated,
    Bubble,
}

impl ExpectationLevel {
    pub fn of(expectation: f64) -> Self {
        if expectation >= policy::BUBBLE_EXPECTATION {
            Self::Bubble
        } else if expectation >= policy::INFLATED_EXPECTATION {
            Self::Inflated
        } else {
            Self::Low
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Low => 0,
            Self::Inflated => 1,
            Self::Bubble => 2,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Inflated => "inflated",
            Self::Bubble => "bubble",
        }
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            Self::Low => "低",
            Self::Inflated => "偏高",
            Self::Bubble => "泡沫",
        }
    }

    /// 媒体查得有多紧：预期吹得越高，越值得去核对遥测。
    /// light：没人核对；probing：记者在申请调阅原始遥测，还没成稿；intense：每家媒体都在翻遥测。
    pub fn press_scrutiny(self) -> &'static str {
        match self {
            Self::Low => "light",
            Self::Inflated => "probing",
            Self::Bubble => "intense",
        }
    }
}

/// 项目的信誉：政府信任见底就算“有前科”。
pub fn credibility_burned(gov_trust: f64) -> bool {
    gov_trust <= policy::BURNED_GOV_TRUST
}

/// state 里信誉的写法。
pub const CREDIBILITY_INTACT: &str = "intact";
pub const CREDIBILITY_BURNED: &str = "burned";
/// state 里本土生命的写法。
pub const NATIVE_STABLE: &str = "stable";
pub const NATIVE_CRASHING: &str = "crashing";

/// 一个回合的事实。
#[derive(Debug, Clone, PartialEq)]
pub struct TurnFacts {
    pub turn: u32,
    pub temp_change_c: f64,
    pub o2_change: f64,
    pub ch4_change: f64,
    pub toxin_change: f64,
    pub radiation_change: f64,
    pub soil_change: f64,
    pub native_change: f64,
    pub habitability_change: f64,
    /// 工程菌总生物量：这一年之前 / 之后。
    pub engineered_before: f64,
    pub engineered_after: f64,
    /// 这一年死绝的菌株。
    pub wiped_out: Vec<String>,
    /// 这一年结算后的行星快照。
    pub planet: PlanetSnapshot,
    /// 结算前的地球账本。
    pub earth: EarthSnapshot,
    pub promises: Vec<PromiseEntry>,
    pub covenant: CovenantView,
    /// 往年留下来的核心记忆。
    pub memories: Vec<String>,
    /// 这一年的大事（记忆权重过线的那些），每条 `T<回合>: 英文事实`。
    pub this_year: Vec<String>,
}

impl TurnFacts {
    pub fn compute(
        earth: &EarthSnapshot,
        planet: &PlanetSnapshot,
        delta: &PlanetDelta,
        turn_events: &[WorldEvent],
        pinned_memories: &[String],
    ) -> Self {
        let this_year = turn_events
            .iter()
            .filter(|event| {
                event.source_module != SourceModule::EarthAi
                    && event.memory_weight >= policy::THIS_YEAR_EVENT_WEIGHT
            })
            .map(ledger::memory_line)
            .collect();
        let covenant = match earth.active_covenant.trim() {
            "" => CovenantView::None,
            line => match CovenantTerms::parse(line) {
                Some(mut terms) => {
                    // 对赌看的是签署之后的累计提升：签署当年不算。
                    if delta.turn > terms.signed_turn {
                        terms.progress += delta.habitability;
                    }
                    CovenantView::Tracked(terms)
                }
                None => CovenantView::Opaque(line.to_owned()),
            },
        };
        let promises = earth
            .promised_milestones
            .iter()
            .map(|line| match PromiseRecord::parse(line) {
                Some(record) => PromiseEntry::Tracked(record),
                None => PromiseEntry::Opaque(line.clone()),
            })
            .collect();
        Self {
            turn: delta.turn,
            temp_change_c: delta.temp_c,
            o2_change: delta.o2_pct,
            ch4_change: delta.ch4_pct,
            toxin_change: delta.toxin_idx,
            radiation_change: delta.radiation_idx,
            soil_change: delta.soil_fertility,
            native_change: delta.native_biomass,
            habitability_change: delta.habitability,
            engineered_before: delta.strain_biomass.iter().map(|s| s.before).sum(),
            engineered_after: delta.strain_biomass.iter().map(|s| s.after).sum(),
            wiped_out: delta
                .strain_biomass
                .iter()
                .filter(|strain| strain.before > 0.0 && strain.after <= 0.0)
                .map(|strain| strain.strain_id.clone())
                .collect(),
            planet: planet.clone(),
            earth: earth.clone(),
            promises,
            covenant,
            memories: pinned_memories.to_vec(),
            this_year,
        }
    }

    /// 往年的核心记忆加上这一年的大事：质询方看的是这一整份。
    pub fn memories_with_this_year(&self) -> Vec<String> {
        self.memories
            .iter()
            .chain(&self.this_year)
            .cloned()
            .collect()
    }

    /// 这一年大事的英文简述。
    pub fn this_year_brief_en(&self) -> String {
        join_or_none(self.this_year.iter().cloned())
    }

    /// 工程菌总生物量的相对变化（%）；之前没有工程菌时为 0。
    pub fn engineered_change_pct(&self) -> f64 {
        if self.engineered_before > 0.0 {
            (self.engineered_after - self.engineered_before) / self.engineered_before * 100.0
        } else {
            0.0
        }
    }

    /// 这一年数据的好坏。
    pub fn year_trend(&self) -> YearTrend {
        YearTrend::classify(
            self.temp_change_c,
            self.o2_change,
            self.habitability_change,
            self.engineered_change_pct(),
        )
    }

    /// 结算前的心理预期档位。
    pub fn expectation_level(&self) -> ExpectationLevel {
        ExpectationLevel::of(self.earth.hype_expectation)
    }

    /// 现金按固定开销还能撑几个回合。
    pub fn runway_turns(&self) -> u32 {
        if self.earth.burn_rate_musd <= 0.0 || self.earth.cash_musd <= 0.0 {
            return 0;
        }
        // 两者都是正数，商向下取整后落在 u32 范围内才有意义；溢出按上限算。
        (self.earth.cash_musd / self.earth.burn_rate_musd)
            .floor()
            .min(f64::from(u32::MAX)) as u32
    }

    /// 期限已到、还没结账的承诺。
    pub fn due_promises(&self) -> Vec<&PromiseRecord> {
        self.promises
            .iter()
            .filter_map(|entry| match entry {
                PromiseEntry::Tracked(record) if record.is_due(self.turn) => Some(record),
                _ => None,
            })
            .collect()
    }

    /// 本回合到期的承诺各自的结论（有验收标准的由 Code 对照快照判好）。
    pub fn due_outcomes(&self) -> Vec<(&PromiseRecord, PromiseOutcome)> {
        self.due_promises()
            .into_iter()
            .map(|record| (record, record.judge(&self.planet)))
            .collect()
    }

    /// 媒体查得有多紧：平时跟着预期档位走；有承诺今年到期落空时一律最紧——
    /// 到期的公开承诺人人都会拿来对照，用不着谁去翻遥测。
    pub fn press_scrutiny(&self) -> &'static str {
        let missed_due = self
            .due_outcomes()
            .iter()
            .any(|(_, outcome)| *outcome == PromiseOutcome::Missed);
        if missed_due {
            ExpectationLevel::Bubble.press_scrutiny()
        } else {
            self.expectation_level().press_scrutiny()
        }
    }

    /// 对赌进度相对工期的快慢；没有对赌或条款读不出时为 `None`。
    pub fn covenant_pace(&self) -> Option<CovenantPace> {
        match &self.covenant {
            CovenantView::Tracked(terms) => {
                Some(terms.pace(self.turn, policy::COVENANT_ON_TRACK_SHARE))
            }
            _ => None,
        }
    }

    /// 这一年星球变化的英文简述：变了多少、变到多少。
    pub fn planet_brief_en(&self) -> String {
        let planet = &self.planet;
        let mut parts = Vec::new();
        let mut moved = |label: &str, change: f64, unit: &str, metric: PlanetMetric| {
            push_move(
                &mut parts,
                label,
                change,
                unit,
                metric.decimals(),
                &metric.value_en(metric.read(planet)),
            );
        };
        moved("Temp", self.temp_change_c, "C", PlanetMetric::TempC);
        moved("O2", self.o2_change, " points", PlanetMetric::O2Pct);
        moved("CH4", self.ch4_change, " points", PlanetMetric::Ch4Pct);
        moved(
            "toxicity",
            self.toxin_change,
            " points",
            PlanetMetric::ToxinIdx,
        );
        moved(
            "radiation",
            self.radiation_change,
            " points",
            PlanetMetric::RadiationIdx,
        );
        moved(
            "soil fertility",
            self.soil_change,
            " points",
            PlanetMetric::SoilFertility,
        );
        moved(
            "habitability",
            self.habitability_change,
            " points",
            PlanetMetric::Habitability,
        );
        moved(
            "native biomass",
            self.native_change,
            "",
            PlanetMetric::NativeBiomass,
        );
        if self.engineered_before > 0.0 {
            let pct = self.engineered_change_pct();
            if pct.abs() >= 0.5 {
                let verb = if pct > 0.0 { "rose" } else { "fell" };
                parts.push(format!(
                    "engineered biomass {verb} {:.0}% ({:.1} -> {:.1})",
                    pct.abs(),
                    self.engineered_before,
                    self.engineered_after
                ));
            }
        } else if self.engineered_after > 0.0 {
            parts.push(format!(
                "engineered biomass established ({:.1})",
                self.engineered_after
            ));
        }
        if !self.wiped_out.is_empty() {
            parts.push(format!("strains wiped out: {}", self.wiped_out.join(", ")));
        }
        if parts.is_empty() {
            "No measurable change this year.".to_owned()
        } else {
            format!("{}.", parts.join("; "))
        }
    }

    /// 行星现状的英文简述：每项读数的绝对值。
    pub fn planet_now_en(&self) -> String {
        PlanetMetric::ALL
            .iter()
            .map(|metric| {
                format!(
                    "{} {}",
                    metric.key(),
                    metric.value_en(metric.read(&self.planet))
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// 地球账本现状的英文简述。
    pub fn ledger_brief_en(&self) -> String {
        format!(
            "cash {:.0} M$, burning {:.0} M$ per turn (about {} turns of runway); public hype \
             {:.0}/100; public and investor expectation {:.0}/100; government trust {:.0}/100; \
             VC patience {:.0}/100",
            self.earth.cash_musd,
            self.earth.burn_rate_musd,
            self.runway_turns(),
            self.earth.public_hype,
            self.earth.hype_expectation,
            self.earth.gov_trust,
            self.earth.vc_patience,
        )
    }

    /// 承诺账本的英文简述：每条承诺的期限状态已由 Code 比好。
    pub fn promises_brief_en(&self) -> String {
        join_or_none(self.promises.iter().map(|entry| match entry {
            PromiseEntry::Tracked(record) => record.brief_en(self.turn),
            PromiseEntry::Opaque(line) => line.clone(),
        }))
    }

    /// 本回合到期的承诺，连同 Code 对照读数判好的结论。
    pub fn due_promises_brief_en(&self) -> String {
        join_or_none(
            self.due_promises()
                .into_iter()
                .map(|record| record.due_brief_en(&self.planet)),
        )
    }

    /// 对赌条款的英文简述。
    pub fn covenant_brief_en(&self) -> String {
        match &self.covenant {
            CovenantView::None => keys::NONE.to_owned(),
            CovenantView::Tracked(terms) => terms.brief_en(
                self.turn,
                terms.pace(self.turn, policy::COVENANT_ON_TRACK_SHARE),
            ),
            CovenantView::Opaque(line) => line.clone(),
        }
    }

    /// 对赌进度的一个词：供 Jev 直接读。
    pub fn covenant_pace_en(&self) -> &'static str {
        match &self.covenant {
            CovenantView::None => keys::NONE,
            CovenantView::Tracked(terms) => terms
                .pace(self.turn, policy::COVENANT_ON_TRACK_SHARE)
                .name(),
            CovenantView::Opaque(_) => keys::UNREADABLE,
        }
    }

    /// 核心记忆的英文简述。承诺后面跟着的中文原话不在其中：那是留给 LLM 引用的，Jev 只读英文。
    pub fn memories_brief_en(&self) -> String {
        join_or_none(
            self.memories
                .iter()
                .map(|memory| ledger::without_quote(memory).to_owned()),
        )
    }

    /// 本回合到期的承诺里，核心记忆还留着原话的那些：`T1: “原话”`。只给 LLM。
    pub fn due_promise_quotes_zh(&self) -> String {
        join_or_none(self.due_promises().into_iter().filter_map(|record| {
            PromiseMemory::find(&self.memories, record)
                .map(|memory| ledger::quote_line(memory.made_turn, &memory.quote_zh))
        }))
    }

    /// 写成给 Jev 的英文 state。带数字的条目每条只有一个数，方便按键取用。
    pub fn to_state(&self) -> AiState {
        AiState::new()
            .with(keys::TURN, self.turn.to_string())
            .with(keys::PLANET_DELTA, self.planet_brief_en())
            .with(keys::TEMP_CHANGE_C, number(self.temp_change_c, 1))
            .with(keys::O2_CHANGE, number(self.o2_change, 2))
            .with(keys::CH4_CHANGE, number(self.ch4_change, 2))
            .with(
                keys::HABITABILITY_CHANGE,
                number(self.habitability_change, 1),
            )
            .with(
                keys::ENGINEERED_CHANGE_PCT,
                number(self.engineered_change_pct(), 0),
            )
            .with(keys::NATIVE_CHANGE, number(self.native_change, 1))
            .with(keys::PLANET_NOW, self.planet_now_en())
            .with(keys::TEMP_NOW_C, number(self.planet.temp_c, 1))
            .with(keys::O2_NOW, number(self.planet.o2_pct, 2))
            .with(keys::HABITABILITY_NOW, number(self.planet.habitability, 1))
            .with(keys::EARTH_LEDGER, self.ledger_brief_en())
            .with(keys::PUBLIC_HYPE, number(self.earth.public_hype, 0))
            .with(
                keys::HYPE_EXPECTATION,
                number(self.earth.hype_expectation, 0),
            )
            .with(keys::GOV_TRUST, number(self.earth.gov_trust, 0))
            .with(keys::VC_PATIENCE, number(self.earth.vc_patience, 0))
            .with(keys::YEAR_DATA, self.year_trend().name())
            .with(keys::EXPECTATION_LEVEL, self.expectation_level().name())
            .with(keys::PRESS_SCRUTINY, self.press_scrutiny())
            .with(
                keys::CREDIBILITY,
                if credibility_burned(self.earth.gov_trust) {
                    CREDIBILITY_BURNED
                } else {
                    CREDIBILITY_INTACT
                },
            )
            .with(
                keys::NATIVE_LIFE,
                if self.native_change <= policy::NATIVE_CRASH {
                    NATIVE_CRASHING
                } else {
                    NATIVE_STABLE
                },
            )
            .with(keys::PAST_PROMISES, self.promises_brief_en())
            .with(keys::PROMISES_DUE_NOW, self.due_promises_brief_en())
            .with(keys::VC_COVENANT, self.covenant_brief_en())
            .with(keys::COVENANT_PACE, self.covenant_pace_en())
            .with(keys::THIS_YEAR_EVENTS, self.this_year_brief_en())
            .with(keys::CORE_MEMORIES, self.memories_brief_en())
    }
}

/// 一项指标这一年的升降和现值；变化小到在给定精度下显示为 0 的不写。
fn push_move(
    parts: &mut Vec<String>,
    label: &str,
    change: f64,
    unit: &str,
    decimals: usize,
    now: &str,
) {
    let shown = format!("{:.decimals$}", change.abs());
    if shown.chars().all(|c| c == '0' || c == '.') {
        return;
    }
    let verb = if change > 0.0 { "rose" } else { "fell" };
    parts.push(format!("{label} {verb} {shown}{unit} to {now}"));
}

/// 给定小数位的数字；四舍五入后是 0 的不带负号。
pub fn number(value: f64, decimals: usize) -> String {
    let shown = format!("{value:.decimals$}");
    match shown.strip_prefix('-') {
        Some(rest) if rest.chars().all(|c| c == '0' || c == '.') => rest.to_owned(),
        _ => shown,
    }
}

fn join_or_none(items: impl Iterator<Item = String>) -> String {
    let items: Vec<String> = items.collect();
    if items.is_empty() {
        keys::NONE.to_owned()
    } else {
        items.join(" | ")
    }
}
