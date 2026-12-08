//! 先算后判：Code 先把快照、变化量和在轨菌株算成一组客观事实，再交给 Jev 评估。
//!
//! Jev 不做数学。涨跌幅、死亡比例、谁跌得最惨、谁是产氧主力，都在这里算好写进英文 state。

use contracts::{
    MutationDirection, PlanetDelta, PlanetSnapshot, SourceModule, StrainCategory, StrainSpec,
    WorldEvent,
};

use crate::policy;
use crate::ports::AiState;
use crate::prompts::{self, keys};

/// 混合触发下 Code 对本回合的裁定：先算后判里的“先算”。
///
/// 真实 Jev 在本株繁荣的危机（氧气冲击、失控升温）上判不出压力，和平静年份分不开，
/// 所以是否唤醒突变生成器改由 Code 按客观事实拍板：五个明显危机直接触发、
/// 明显平静直接压制，只有中间地带（`Ambiguous`）才交给 Jev 的选择压力定夺。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crisis {
    /// 冰点以下继续骤降、工程菌大量冻死、本土菌还在：幸存者与本土菌共生。
    ColdCrash,
    /// 氧气猛涨毒杀本土厌氧菌：本土菌反扑捕食产氧菌。
    OxygenShock,
    /// 本土宿主趋近灭绝、病毒断粮：病毒跨界逃逸到工程菌。
    HostCollapse,
    /// 星球过热且仍在快速升温、产甲烷菌在场：嗜热失控增殖。
    MethaneRunaway,
    /// 其他原因的大规模死亡：靠高突变率试错的幸存株。
    DieOff,
    /// 中间地带：有中度压力但不是明显危机，交给 Jev 判。
    Ambiguous,
    /// 明显平静：无需唤醒，Code 直接压制，不调用 Jev。
    Calm,
}

impl Crisis {
    /// 五个明显危机：Code 直接触发，不看 Jev 的选择压力。
    pub fn is_hard_crisis(self) -> bool {
        !matches!(self, Self::Ambiguous | Self::Calm)
    }

    /// 明显危机对应的保底突变方向：Jev 给不出具体方向时用它兜底。
    pub fn suggested_direction(self) -> Option<MutationDirection> {
        Some(match self {
            Self::ColdCrash => MutationDirection::Symbiosis,
            Self::OxygenShock => MutationDirection::Predation,
            Self::HostCollapse => MutationDirection::ParasiticEscape,
            Self::MethaneRunaway | Self::DieOff => MutationDirection::RunawayGrowth,
            Self::Ambiguous | Self::Calm => return None,
        })
    }

    /// 混合触发的唤醒裁定：唤不唤醒 LLM、按哪个方向突变。引擎和体验台都只认这一处。
    ///
    /// 明显危机 Code 直接拍板，中间地带看 Jev 的选择压力过不过唤醒线；方向取 Jev 判的，
    /// Jev 给不出具体方向时用危机对应的保底方向。返回 `None` 即不唤醒。
    pub fn wake(
        self,
        selection_pressure: f64,
        jev_direction: Option<MutationDirection>,
    ) -> Option<MutationDirection> {
        if self == Self::Calm {
            return None;
        }
        let triggered =
            self.is_hard_crisis() || selection_pressure > policy::MUTATION_WAKE_THRESHOLD;
        if !triggered {
            return None;
        }
        jev_direction.or_else(|| self.suggested_direction())
    }

    /// 给 LLM 看的英文裁定：今年是什么把生态推到了转折点。
    ///
    /// 由 Code 按事实判定后交给 LLM 作为叙事落点，LLM 不必自己从原始数字里估量轻重。
    pub fn describe_en(self) -> &'static str {
        match self {
            Self::ColdCrash => {
                "cold crash: the frozen planet cooled further and the engineered strains suffered \
                 a mass die-off"
            }
            Self::OxygenShock => {
                "oxygen shock: an oxygen surge is poisoning the native anaerobic life"
            }
            Self::HostCollapse => {
                "host collapse: native life is nearly gone, leaving viruses without their hosts"
            }
            Self::MethaneRunaway => {
                "runaway heating: the planet is overheating fast while methane producers thrive"
            }
            Self::DieOff => "mass die-off of the engineered strains",
            Self::Ambiguous => {
                "no single decisive crisis: moderate stress that the judge rated as pivotal"
            }
            Self::Calm => "a calm year with no pivotal pressure",
        }
    }
}

/// 阶段一这一年给某株菌写下的死因：它的“菌量下降 / 灭绝”事件里冒号后面那一段。
///
/// 事件原文形如 `Strain 'name' (strain-1) declined from 83.3 to 67.7: cold (mean temperature
/// -62.1 C is below its minimum -60.0 C).`，按括号里的菌株 ID 认。
pub fn decline_cause_en(turn_events: &[WorldEvent], strain_id: &str) -> Option<String> {
    let tag = format!("({strain_id})");
    turn_events
        .iter()
        .filter(|event| event.source_module == SourceModule::EcoSim)
        .find_map(|event| {
            let (_, rest) = event.fact_en.split_once(&tag)?;
            if !(rest.contains("declined from") || rest.contains("went extinct")) {
                return None;
            }
            let (_, cause) = rest.split_once(": ")?;
            Some(cause.trim().trim_end_matches('.').to_owned())
        })
}

/// 相对变化（%）；原值为 0 时记 0。
fn change_pct(before: f64, after: f64) -> f64 {
    if before > 0.0 {
        (after - before) / before * 100.0
    } else {
        0.0
    }
}

/// 一株工程菌在本回合的事实。
#[derive(Debug, Clone, PartialEq)]
pub struct StrainFact {
    pub id: String,
    pub category: StrainCategory,
    pub o2_delta: f64,
    pub ch4_delta: f64,
    pub toxin_clear_rate: f64,
    /// 变异风险 (0~1)：基因工坊按 Jev 判的基因不稳定程度累加上来的。
    pub mutation_risk: f64,
    /// 耐温区间 (°C)。
    pub temp_min: f64,
    pub temp_max: f64,
    /// 本回合结算前的生物量。
    pub before: f64,
    /// 本回合结算后的生物量；0 即灭绝。
    pub after: f64,
    /// 阶段一写下的这一年的死因（菌量下降或灭绝时才有），原样取自它的事件。
    pub decline_cause_en: Option<String>,
    /// 菌株当前全部数值的英文简述（与基因魔改时的基础菌株简述同一种写法），
    /// 给 LLM 做突变补丁的量级参照。
    pub traits_en: String,
}

impl StrainFact {
    pub fn alive(&self) -> bool {
        self.after > 0.0
    }

    /// 本回合生物量的相对变化（%）。
    pub fn change_pct(&self) -> f64 {
        change_pct(self.before, self.after)
    }

    /// 类别 + 代谢角色的英文描述。
    fn role_en(&self) -> String {
        let mut roles = vec![match self.category {
            StrainCategory::Bacteria => "bacteria",
            StrainCategory::Fungi => "fungi",
            StrainCategory::Virus => "virus",
        }];
        if self.o2_delta > 0.0 {
            roles.push("O2 producer");
        }
        if self.ch4_delta > 0.0 {
            roles.push("CH4 producer");
        }
        if self.toxin_clear_rate > 0.0 {
            roles.push("detoxifier");
        }
        roles.join(", ")
    }
}

/// 一个回合的选择压力事实。
#[derive(Debug, Clone, PartialEq)]
pub struct PressureFacts {
    /// 刚结算完的那一年。
    pub turn: u32,
    pub temp_c: f64,
    pub temp_change_c: f64,
    pub o2_pct: f64,
    /// 氧气占比的变化（百分点）。
    pub o2_change: f64,
    pub ch4_pct: f64,
    /// 甲烷占比的变化（百分点）。
    pub ch4_change: f64,
    pub toxin_idx: f64,
    pub radiation_idx: f64,
    pub native_biomass: f64,
    /// 本土生物量的相对变化（%）。
    pub native_change_pct: f64,
    /// 全部工程菌的生物量之和。
    pub engineered_biomass: f64,
    /// 工程菌总量的相对变化（%）：负数是死亡比例。
    pub engineered_change_pct: f64,
    pub strains: Vec<StrainFact>,
}

impl PressureFacts {
    /// 从快照、变化量和在轨菌株算出事实。菌株在变化量里没有记录时，按生物量没变处理。
    ///
    /// 菌株的死因不在这里算：照 `turn_events` 里阶段一写下的原话取。
    pub fn compute(
        planet: &PlanetSnapshot,
        delta: &PlanetDelta,
        active_strains: &[StrainSpec],
        turn_events: &[WorldEvent],
    ) -> Self {
        let strains: Vec<StrainFact> = active_strains
            .iter()
            .map(|strain| {
                let (before, after) = delta
                    .strain_biomass
                    .iter()
                    .find(|change| change.strain_id == strain.id)
                    .map_or((strain.biomass, strain.biomass), |change| {
                        (change.before, change.after)
                    });
                StrainFact {
                    id: strain.id.clone(),
                    category: strain.category,
                    o2_delta: strain.o2_delta,
                    ch4_delta: strain.ch4_delta,
                    toxin_clear_rate: strain.toxin_clear_rate,
                    mutation_risk: strain.mutation_risk,
                    temp_min: strain.temp_min,
                    temp_max: strain.temp_max,
                    before,
                    after,
                    decline_cause_en: decline_cause_en(turn_events, &strain.id),
                    traits_en: prompts::strain_brief_en(strain),
                }
            })
            .collect();
        let engineered_before = strains.iter().fold(0.0, |total, fact| total + fact.before);
        let engineered_after = strains.iter().fold(0.0, |total, fact| total + fact.after);
        Self {
            turn: delta.turn,
            temp_c: planet.temp_c,
            temp_change_c: delta.temp_c,
            o2_pct: planet.o2_pct,
            o2_change: delta.o2_pct,
            ch4_pct: planet.ch4_pct,
            ch4_change: delta.ch4_pct,
            toxin_idx: planet.toxin_idx,
            radiation_idx: planet.radiation_idx,
            native_biomass: planet.native_biomass,
            native_change_pct: change_pct(
                planet.native_biomass - delta.native_biomass,
                planet.native_biomass,
            ),
            engineered_biomass: engineered_after,
            engineered_change_pct: change_pct(engineered_before, engineered_after),
            strains,
        }
    }

    /// Code 对本回合的裁定（混合触发的“先算”部分）。阈值集中在 [`policy`]。
    ///
    /// 从上到下第一条命中的生效，顺序与危机的严重程度一致。
    pub fn crisis(&self) -> Crisis {
        let die_off = self.engineered_change_pct;
        if die_off <= policy::COLD_CRASH_DIEOFF_PCT
            && self.temp_change_c <= policy::COLD_CRASH_TEMP_DROP_C
            && self.temp_c < 0.0
            && self.native_biomass > 0.0
            && self.most_declined().is_some()
        {
            Crisis::ColdCrash
        } else if self.o2_change >= policy::OXYGEN_SURGE_PCT
            && self.native_change_pct <= policy::NATIVE_COLLAPSE_PCT
            && self.native_biomass > 0.0
            && self.top_o2_producer().is_some()
        {
            Crisis::OxygenShock
        } else if self.largest_virus().is_some()
            && self.largest_cellular().is_some()
            && self.native_biomass <= policy::HOST_COLLAPSE_NATIVE_FLOOR
            && self.native_change_pct <= policy::NATIVE_COLLAPSE_PCT
        {
            Crisis::HostCollapse
        } else if self.temp_change_c >= policy::METHANE_TEMP_RISE_C
            && self.temp_c >= policy::METHANE_TEMP_FLOOR_C
            && self.top_ch4_producer().is_some()
        {
            Crisis::MethaneRunaway
        } else if die_off <= policy::MASS_DIEOFF_PCT && self.most_declined().is_some() {
            Crisis::DieOff
        } else if die_off <= policy::MODERATE_DIEOFF_PCT
            || self.temp_change_c <= policy::MODERATE_TEMP_DROP_C
            || self.native_change_pct <= policy::NATIVE_COLLAPSE_PCT
        {
            Crisis::Ambiguous
        } else {
            Crisis::Calm
        }
    }

    /// 跌得最惨那株菌这一年的死因：阶段一在它的事件里写下的原话（冻死、热死、饿死、辐射、
    /// 被本土菌挤占、宿主不足）。阶段一没有写（下降不到报告线）时为 `None`。
    pub fn die_off_cause_en(&self) -> Option<String> {
        let fact = self.most_declined()?;
        let cause = fact.decline_cause_en.as_deref()?;
        Some(format!("{} is dying of {cause}", fact.id))
    }

    /// 给 LLM 看的叙事落点：Code 的危机裁定，算得出死因时把死因一并写上。
    ///
    /// 大规模死亡而又算不出死因时照实说“没有单一主因”。
    pub fn decisive_pressure_en(&self, crisis: Crisis) -> String {
        let verdict = crisis.describe_en();
        match (self.die_off_cause_en(), crisis) {
            // 中间地带而又算得出死因：死因就是落点，不再带上“没有单一的决定性危机”那句裁定。
            (Some(cause), Crisis::Ambiguous) => {
                format!("engineered cells are dying this year; what is killing them: {cause}")
            }
            (Some(cause), _) => format!("{verdict}; what killed the engineered cells: {cause}"),
            (None, Crisis::DieOff) => format!("{verdict} with no single dominant cause"),
            (None, _) => verdict.to_owned(),
        }
    }

    /// 还活着的工程菌。
    pub fn living(&self) -> impl Iterator<Item = &StrainFact> {
        self.strains.iter().filter(|fact| fact.alive())
    }

    pub fn is_living(&self, strain_id: &str) -> bool {
        self.living().any(|fact| fact.id == strain_id)
    }

    /// 活着的菌株里 `score` 最高的一株；`score` 返回 `None` 的不参选，并列时取靠前的。
    fn pick(&self, score: impl Fn(&StrainFact) -> Option<f64>) -> Option<&StrainFact> {
        let mut best: Option<(&StrainFact, f64)> = None;
        for fact in self.living() {
            let Some(value) = score(fact) else {
                continue;
            };
            if best.is_none_or(|(_, top)| value > top) {
                best = Some((fact, value));
            }
        }
        best.map(|(fact, _)| fact)
    }

    /// 本回合跌得最惨、但还活着的菌株。
    pub fn most_declined(&self) -> Option<&StrainFact> {
        self.pick(|fact| (fact.change_pct() < 0.0).then(|| -fact.change_pct()))
    }

    /// 产氧主力：产氧系数 × 生物量最大。
    pub fn top_o2_producer(&self) -> Option<&StrainFact> {
        self.pick(|fact| (fact.o2_delta > 0.0).then_some(fact.o2_delta * fact.after))
    }

    /// 产甲烷主力：产甲烷系数 × 生物量最大。
    pub fn top_ch4_producer(&self) -> Option<&StrainFact> {
        self.pick(|fact| (fact.ch4_delta > 0.0).then_some(fact.ch4_delta * fact.after))
    }

    /// 生物量最大的病毒。
    pub fn largest_virus(&self) -> Option<&StrainFact> {
        self.pick(|fact| (fact.category == StrainCategory::Virus).then_some(fact.after))
    }

    /// 生物量最大的细胞生物（细菌 / 真菌）。
    pub fn largest_cellular(&self) -> Option<&StrainFact> {
        self.pick(|fact| (fact.category != StrainCategory::Virus).then_some(fact.after))
    }

    /// 本回合变化的一句英文陈述。
    pub fn delta_brief_en(&self) -> String {
        format!(
            "Temp {:+.1}C to {:.1}C; O2 {:+.1}% to {:.1}%; CH4 {:+.1}% to {:.1}%; \
             native biomass {:+.0}% to {:.1}; engineered biomass {:+.0}% to {:.1}.",
            self.temp_change_c,
            self.temp_c,
            self.o2_change,
            self.o2_pct,
            self.ch4_change,
            self.ch4_pct,
            self.native_change_pct,
            self.native_biomass,
            self.engineered_change_pct,
            self.engineered_biomass,
        )
    }

    /// 星球现状的一句英文陈述（质检用）。
    pub fn planet_brief_en(&self) -> String {
        format!(
            "Temp {:.1}C, O2 {:.1}%, CH4 {:.1}%, radiation {:.0}/100, toxicity {:.0}/100, \
             native biomass {:.1}",
            self.temp_c,
            self.o2_pct,
            self.ch4_pct,
            self.radiation_idx,
            self.toxin_idx,
            self.native_biomass,
        )
    }

    /// 活着的菌株清单。
    pub fn living_brief_en(&self) -> String {
        let lines: Vec<String> = self
            .living()
            .map(|fact| {
                format!(
                    "{} ({}, mutation risk {:.2}): biomass {:.1} -> {:.1} ({:+.0}%)",
                    fact.id,
                    fact.role_en(),
                    fact.mutation_risk,
                    fact.before,
                    fact.after,
                    fact.change_pct(),
                )
            })
            .collect();
        if lines.is_empty() {
            "none".to_owned()
        } else {
            lines.join("; ")
        }
    }

    /// 活着的菌株的当前数值，每株一句（突变补丁的量级参照，只给 LLM）。
    pub fn living_traits_en(&self) -> String {
        let lines: Vec<&str> = self.living().map(|fact| fact.traits_en.as_str()).collect();
        if lines.is_empty() {
            "none".to_owned()
        } else {
            lines.join("; ")
        }
    }

    /// 已灭绝的菌株清单。
    pub fn extinct_brief_en(&self) -> String {
        let ids: Vec<&str> = self
            .strains
            .iter()
            .filter(|fact| !fact.alive())
            .map(|fact| fact.id.as_str())
            .collect();
        if ids.is_empty() {
            "none".to_owned()
        } else {
            ids.join(", ")
        }
    }

    /// 写成喂给 Jev / LLM 的英文 state。数值各占一项，免得 AI 去算。
    pub fn to_state(&self) -> AiState {
        let mut state = AiState::new()
            .with(keys::TURN, self.turn.to_string())
            .with(keys::PLANET_DELTA, self.delta_brief_en())
            .with(keys::TEMP_C, format!("{:.1}", self.temp_c))
            .with(keys::TEMP_CHANGE_C, format!("{:+.1}", self.temp_change_c))
            .with(keys::O2_PCT, format!("{:.1}", self.o2_pct))
            .with(keys::O2_CHANGE, format!("{:+.1}", self.o2_change))
            .with(keys::CH4_PCT, format!("{:.1}", self.ch4_pct))
            .with(keys::CH4_CHANGE, format!("{:+.1}", self.ch4_change))
            .with(keys::NATIVE_BIOMASS, format!("{:.1}", self.native_biomass))
            .with(
                keys::NATIVE_CHANGE_PCT,
                format!("{:+.1}", self.native_change_pct),
            )
            .with(
                keys::ENGINEERED_BIOMASS,
                format!("{:.1}", self.engineered_biomass),
            )
            .with(
                keys::ENGINEERED_CHANGE_PCT,
                format!("{:+.1}", self.engineered_change_pct),
            )
            .with(keys::LIVING_STRAINS, self.living_brief_en())
            .with(keys::EXTINCT_STRAINS, self.extinct_brief_en());
        let focus = [
            (keys::MOST_DECLINED_STRAIN, self.most_declined()),
            (keys::TOP_O2_PRODUCER, self.top_o2_producer()),
            (keys::TOP_CH4_PRODUCER, self.top_ch4_producer()),
            (keys::VIRUS_STRAIN, self.largest_virus()),
            (keys::LARGEST_CELLULAR_STRAIN, self.largest_cellular()),
        ];
        for (key, pick) in focus {
            if let Some(fact) = pick {
                state = state.with(key, fact.id.clone());
            }
        }
        state
    }
}
