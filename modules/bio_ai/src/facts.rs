//! 先算后判：Code 先把快照、变化量和在轨菌株算成一组客观事实，再交给 Jev 评估。
//!
//! Jev 不做数学。涨跌幅、死亡比例、谁跌得最惨、谁是产氧主力，都在这里算好写进英文 state。

use contracts::{PlanetDelta, PlanetSnapshot, StrainCategory, StrainSpec};

use crate::ports::AiState;
use crate::prompts::keys;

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
    /// 本回合结算前的生物量。
    pub before: f64,
    /// 本回合结算后的生物量；0 即灭绝。
    pub after: f64,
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
    pub fn compute(
        planet: &PlanetSnapshot,
        delta: &PlanetDelta,
        active_strains: &[StrainSpec],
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
                    before,
                    after,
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
