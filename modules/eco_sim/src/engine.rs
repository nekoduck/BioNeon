//! `IEcoSimEngine` 的硬编码实现。
//!
//! 每年的结算是一套写死的规则，没有公式推演：
//! 1. 菌群：逐个判定是否受到致命威胁（饿 / 冻 / 热 / 辐射 / 被本土菌挤占）。
//!    受威胁就按固定比例衰减；否则按增殖率增长，并贡献自己的能力；
//! 2. 阶梯：根据健康菌群的能力，五条阶梯各走（或不走）一格；
//! 3. 星球数值直接从阶梯上读出，宜居指数 = 已达标项的得分之和。

use contracts::{
    HABITABILITY_WIN_THRESHOLD, IEcoSimEngine, PayloadTier, PlanetDelta, PlanetSnapshot,
    SourceModule, StrainBiomassDelta, StrainCategory, StrainPatch, StrainSpec, WorldEvent,
};
use serde::{Deserialize, Serialize};

use crate::genes;
use crate::rng::SimRng;
use crate::script::{
    ARK_BIOMASS, ATP_BUDGET, BIOMASS_CAP, DIE_OFF_SURVIVAL, EXTINCT_BELOW, FUNGI_NATIVE_LIMIT,
    GREENHOUSE_LADDER, GREENHOUSE_START, ICEBALL_TEMP_C, NATIVE_LADDER, OXYGEN_LADDER,
    PROBE_BIOMASS, PROBE_CRASH_CHANCE, RADIATION_BY_OXYGEN, SOIL_LADDER, STARVATION_SURVIVAL,
    TOXIN_LADDER, habitability, habitability_checklist,
};

/// 阶段一仿真引擎。全部状态可序列化，随存档保存。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EcoSimEngine {
    planet: PlanetSnapshot,
    /// 在轨菌群；灭绝的保留在表里，`biomass` 为 0。
    colonies: Vec<StrainSpec>,
    rng: SimRng,
    /// 五条阶梯当前所在的格。
    greenhouse: usize,
    oxygen: usize,
    toxin: usize,
    soil: usize,
    native: usize,
    /// 温室阶梯上一年的走向，用来只在走向变化时报事件。
    trend: GreenhouseTrend,
    /// 投放时产生、等下一次结算一并上报的事件。
    pending_events: Vec<WorldEvent>,
}

/// 温室阶梯当年的走向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum GreenhouseTrend {
    /// 没有菌群在产甲烷或产氧。
    Idle,
    /// 产甲烷多于产氧：上一格。
    Warming,
    /// 产氧多于产甲烷：下一格。
    Cooling,
    /// 产甲烷与产氧相等：不动。
    Balanced,
}

impl GreenhouseTrend {
    /// `(英文事实, 中文展示)`。
    const fn describe(self) -> (&'static str, &'static str) {
        match self {
            Self::Idle => (
                "No active strain is changing methane; temperature holds.",
                "没有健康菌群在改变甲烷：温度停在当前水平",
            ),
            Self::Warming => (
                "Methane is accumulating: the greenhouse effect strengthens and the planet warms.",
                "甲烷净增加：温室效应增强，星球升温",
            ),
            Self::Cooling => (
                "Oxygen burns more methane than the strains replenish: the greenhouse effect weakens and the planet cools.",
                "甲烷净减少：氧气烧掉的甲烷多于菌群补充的量，温室效应减弱，星球降温",
            ),
            Self::Balanced => (
                "Methane budget balanced: production offsets oxidation and temperature holds.",
                "甲烷收支打平：产甲烷刚好补上被氧气烧掉的量，温度不再变化",
            ),
        }
    }
}

/// 菌群当年面临的致命威胁，按优先级从高到低判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Threat {
    Starvation,
    Cold,
    Heat,
    Radiation,
    NativeCrowding,
}

impl Threat {
    /// 按回合初的环境判定菌群受到的威胁；`None` 表示健康。
    fn to(colony: &StrainSpec, env: &PlanetSnapshot) -> Option<Self> {
        if colony.atp_cost > ATP_BUDGET {
            Some(Self::Starvation)
        } else if env.temp_c < colony.temp_min {
            Some(Self::Cold)
        } else if env.temp_c > colony.temp_max {
            Some(Self::Heat)
        } else if env.radiation_idx > colony.radiation_resist {
            Some(Self::Radiation)
        } else if colony.category == StrainCategory::Fungi
            && env.native_biomass > FUNGI_NATIVE_LIMIT
            && !genes::suppresses_native(colony)
        {
            Some(Self::NativeCrowding)
        } else {
            None
        }
    }

    /// 受威胁时每年的存活比例。
    const fn survival(self) -> f64 {
        match self {
            Self::Starvation => STARVATION_SURVIVAL,
            _ => DIE_OFF_SURVIVAL,
        }
    }

    /// 死因说明：`(英文事实, 中文展示)`。
    fn cause(self, colony: &StrainSpec, env: &PlanetSnapshot) -> (String, String) {
        match self {
            Self::Starvation => (
                format!(
                    "starved by ATP overload (cost {:.1} > budget {ATP_BUDGET:.0})",
                    colony.atp_cost
                ),
                format!(
                    "ATP 代谢过载，入不敷出饿死（能耗 {:.1} > 预算 {ATP_BUDGET:.0}）",
                    colony.atp_cost
                ),
            ),
            Self::Cold => (
                format!(
                    "frozen (mean temperature {:.1} C is below its minimum {:.1} C)",
                    env.temp_c, colony.temp_min
                ),
                format!(
                    "低温冻死（均温 {:.1}°C 低于耐受下限 {:.1}°C）",
                    env.temp_c, colony.temp_min
                ),
            ),
            Self::Heat => (
                format!(
                    "overheated (mean temperature {:.1} C is above its maximum {:.1} C)",
                    env.temp_c, colony.temp_max
                ),
                format!(
                    "高温热死（均温 {:.1}°C 高于耐受上限 {:.1}°C）",
                    env.temp_c, colony.temp_max
                ),
            ),
            Self::Radiation => (
                format!(
                    "killed by radiation (radiation {:.0} exceeds its resistance {:.0})",
                    env.radiation_idx, colony.radiation_resist
                ),
                format!(
                    "辐射致死（辐射 {:.0} 高于抗性 {:.0}）",
                    env.radiation_idx, colony.radiation_resist
                ),
            ),
            Self::NativeCrowding => (
                format!(
                    "crowded out by native microbes (native biomass {:.0} > {FUNGI_NATIVE_LIMIT:.0})",
                    env.native_biomass
                ),
                format!(
                    "被本土菌群挤占，真菌无法立足（本土生物量 {:.0} > {FUNGI_NATIVE_LIMIT:.0}）",
                    env.native_biomass
                ),
            ),
        }
    }
}

/// 健康菌群当年贡献的能力合计。
#[derive(Debug, Default)]
struct Activity {
    /// 产甲烷系数合计。
    methane: f64,
    /// 产氧系数合计。
    oxygen: f64,
    detox: bool,
    soil: bool,
    suppress_native: bool,
}

impl EcoSimEngine {
    /// 以给定种子创建一颗开局状态的 Rust-1。
    pub fn new(seed: u64) -> Self {
        let mut engine = Self {
            planet: PlanetSnapshot::default(),
            colonies: Vec::new(),
            rng: SimRng::new(seed),
            greenhouse: GREENHOUSE_START,
            oxygen: 0,
            toxin: 0,
            soil: 0,
            native: 0,
            trend: GreenhouseTrend::Idle,
            pending_events: Vec::new(),
        };
        engine.write_planet(1);
        engine
    }

    /// 把五条阶梯当前格上的数值写进星球快照。
    fn write_planet(&mut self, turn: u32) {
        let (ch4_pct, temp_c) = GREENHOUSE_LADDER[self.greenhouse];
        let mut planet = PlanetSnapshot {
            turn,
            temp_c,
            o2_pct: OXYGEN_LADDER[self.oxygen],
            ch4_pct,
            toxin_idx: TOXIN_LADDER[self.toxin],
            radiation_idx: RADIATION_BY_OXYGEN[self.oxygen],
            soil_fertility: SOIL_LADDER[self.soil],
            native_biomass: NATIVE_LADDER[self.native],
            habitability: 0.0,
        };
        planet.habitability = habitability(&planet);
        self.planet = planet;
    }

    /// 把补丁的属性修正加到目标菌株上。
    fn apply_patch(&mut self, patch: &StrainPatch, year: u32) -> WorldEvent {
        let Some(colony) = self
            .colonies
            .iter_mut()
            .find(|colony| colony.id == patch.target_strain_id)
        else {
            return event(
                year,
                0.1,
                format!(
                    "Patch '{}' ignored: strain '{}' is not on the planet.",
                    patch.trait_name_zh, patch.target_strain_id
                ),
                format!(
                    "补丁「{}」找不到目标菌株 {}，已忽略",
                    patch.trait_name_zh, patch.target_strain_id
                ),
            );
        };
        let modifiers = &patch.modifiers;
        colony.atp_cost = (colony.atp_cost + modifiers.atp_cost).max(0.0);
        colony.growth_rate = (colony.growth_rate + modifiers.growth_rate).max(0.0);
        colony.o2_delta += modifiers.o2_delta;
        colony.ch4_delta += modifiers.ch4_delta;
        colony.toxin_clear_rate = (colony.toxin_clear_rate + modifiers.toxin_clear_rate).max(0.0);
        colony.radiation_resist =
            (colony.radiation_resist + modifiers.radiation_resist).clamp(0.0, 100.0);
        colony.temp_min += modifiers.temp_min;
        colony.temp_max += modifiers.temp_max;
        colony.mutation_risk = (colony.mutation_risk + modifiers.mutation_risk).clamp(0.0, 1.0);
        event(
            year,
            0.5,
            format!(
                "Strain '{}' ({}) was patched: {}",
                colony.name, colony.id, patch.fact_en
            ),
            format!(
                "{} 获得性状「{}」：{}",
                colony.name, patch.trait_name_zh, patch.mechanism_zh
            ),
        )
    }

    /// 结算所有在轨菌群：受威胁的衰减，健康的增长并贡献能力。
    fn settle_colonies(
        &mut self,
        env: &PlanetSnapshot,
        events: &mut Vec<WorldEvent>,
    ) -> (Activity, Vec<StrainBiomassDelta>) {
        let year = env.turn;
        let mut activity = Activity::default();
        let mut strain_biomass = Vec::new();
        for colony in &mut self.colonies {
            if colony.biomass <= 0.0 {
                continue;
            }
            let stock_before = colony.biomass;
            match Threat::to(colony, env) {
                Some(threat) => {
                    let (cause_en, cause_zh) = threat.cause(colony, env);
                    colony.biomass *= threat.survival();
                    if colony.biomass < EXTINCT_BELOW {
                        colony.biomass = 0.0;
                        events.push(event(
                            year,
                            0.9,
                            format!(
                                "Strain '{}' ({}) went extinct: {cause_en}.",
                                colony.name, colony.id
                            ),
                            format!("{} 灭绝，死因：{cause_zh}", colony.name),
                        ));
                    } else {
                        events.push(event(
                            year,
                            0.6,
                            format!(
                                "Strain '{}' ({}) collapsed from {stock_before:.1} to {:.1}: {cause_en}.",
                                colony.name, colony.id, colony.biomass
                            ),
                            format!(
                                "{} 菌量锐减 {stock_before:.1} → {:.1}，原因：{cause_zh}",
                                colony.name, colony.biomass
                            ),
                        ));
                    }
                }
                None => {
                    colony.biomass = (colony.biomass * (1.0 + colony.growth_rate)).min(BIOMASS_CAP);
                    activity.methane += colony.ch4_delta.max(0.0);
                    activity.oxygen += colony.o2_delta.max(0.0);
                    activity.detox |= colony.toxin_clear_rate > 0.0;
                    activity.soil |= genes::builds_soil(colony);
                    activity.suppress_native |= genes::suppresses_native(colony);
                }
            }
            strain_biomass.push(StrainBiomassDelta {
                strain_id: colony.id.clone(),
                before: stock_before,
                after: colony.biomass,
            });
        }
        (activity, strain_biomass)
    }

    /// 根据健康菌群的能力，让五条阶梯各走（或不走）一格。
    fn move_ladders(&mut self, activity: &Activity, year: u32, events: &mut Vec<WorldEvent>) {
        let trend = if activity.methane > activity.oxygen {
            GreenhouseTrend::Warming
        } else if activity.methane < activity.oxygen {
            GreenhouseTrend::Cooling
        } else if activity.oxygen > 0.0 {
            GreenhouseTrend::Balanced
        } else {
            GreenhouseTrend::Idle
        };
        match trend {
            GreenhouseTrend::Warming => {
                self.greenhouse = step_up(self.greenhouse, GREENHOUSE_LADDER.len());
            }
            GreenhouseTrend::Cooling => self.greenhouse = self.greenhouse.saturating_sub(1),
            GreenhouseTrend::Balanced | GreenhouseTrend::Idle => {}
        }
        if trend != self.trend {
            self.trend = trend;
            let (fact_en, display_zh) = trend.describe();
            events.push(event(year, 0.6, fact_en.to_owned(), display_zh.to_owned()));
        }
        if activity.oxygen > 0.0 {
            self.oxygen = step_up(self.oxygen, OXYGEN_LADDER.len());
        }
        if activity.detox {
            self.toxin = step_up(self.toxin, TOXIN_LADDER.len());
        }
        if activity.soil {
            self.soil = step_up(self.soil, SOIL_LADDER.len());
        }
        if activity.suppress_native {
            self.native = step_up(self.native, NATIVE_LADDER.len());
        }
    }
}

impl Default for EcoSimEngine {
    fn default() -> Self {
        Self::new(0)
    }
}

impl IEcoSimEngine for EcoSimEngine {
    fn init_planet(&mut self, seed: u64) -> PlanetSnapshot {
        *self = Self::new(seed);
        self.planet.clone()
    }

    fn validate_strain_budget(&self, strain: &StrainSpec) -> (bool, f64) {
        let overload = ((strain.atp_cost - ATP_BUDGET) / ATP_BUDGET).max(0.0);
        (strain.atp_cost <= ATP_BUDGET, overload)
    }

    fn deploy_strain(&mut self, strain: StrainSpec, payload_tier: PayloadTier) {
        let year = self.planet.turn;
        let (tier_en, tier_zh, payload) = match payload_tier {
            PayloadTier::Probe => ("probe", "探针", PROBE_BIOMASS),
            PayloadTier::Ark => ("ark", "方舟", ARK_BIOMASS),
        };
        if payload_tier == PayloadTier::Probe && self.rng.next_f64() < PROBE_CRASH_CHANCE {
            self.pending_events.push(event(
                year,
                0.4,
                format!(
                    "A probe carrying strain '{}' ({}) crashed on landing; nothing was delivered.",
                    strain.name, strain.id
                ),
                format!("探针在着陆时坠毁：{} 这一发没有送达", strain.name),
            ));
            return;
        }
        match self
            .colonies
            .iter_mut()
            .find(|colony| colony.id == strain.id)
        {
            Some(colony) => {
                let stock_before = colony.biomass;
                colony.biomass = (colony.biomass + payload).min(BIOMASS_CAP);
                self.pending_events.push(event(
                    year,
                    0.2,
                    format!(
                        "A {tier_en} resupplied strain '{}' ({}): biomass {stock_before:.1} -> {:.1}.",
                        colony.name, colony.id, colony.biomass
                    ),
                    format!(
                        "{tier_zh}补给：{} 菌量 {stock_before:.1} → {:.1}",
                        colony.name, colony.biomass
                    ),
                ));
            }
            None => {
                self.pending_events.push(event(
                    year,
                    0.3,
                    format!(
                        "A {tier_en} delivered strain '{}' ({}) with biomass {payload:.0}.",
                        strain.name, strain.id
                    ),
                    format!("{tier_zh}着陆：{} 落地，初始菌量 {payload:.0}", strain.name),
                ));
                self.colonies.push(StrainSpec {
                    biomass: payload,
                    ..strain
                });
            }
        }
    }

    fn step_turn(
        &mut self,
        external_patches: Option<Vec<StrainPatch>>,
    ) -> (PlanetSnapshot, PlanetDelta, Vec<WorldEvent>) {
        let year = self.planet.turn;
        let before = self.planet.clone();
        let mut events = std::mem::take(&mut self.pending_events);

        for patch in external_patches.unwrap_or_default() {
            events.push(self.apply_patch(&patch, year));
        }
        let (activity, strain_biomass) = self.settle_colonies(&before, &mut events);
        self.move_ladders(&activity, year, &mut events);
        self.write_planet(year + 1);
        events.extend(milestone_events(&before, &self.planet, year));

        let delta = PlanetDelta {
            turn: year,
            temp_c: self.planet.temp_c - before.temp_c,
            o2_pct: self.planet.o2_pct - before.o2_pct,
            ch4_pct: self.planet.ch4_pct - before.ch4_pct,
            toxin_idx: self.planet.toxin_idx - before.toxin_idx,
            radiation_idx: self.planet.radiation_idx - before.radiation_idx,
            soil_fertility: self.planet.soil_fertility - before.soil_fertility,
            native_biomass: self.planet.native_biomass - before.native_biomass,
            habitability: self.planet.habitability - before.habitability,
            strain_biomass,
        };
        (self.planet.clone(), delta, events)
    }
}

/// 阶梯上一格，到顶则停住。
fn step_up(index: usize, ladder_len: usize) -> usize {
    (index + 1).min(ladder_len - 1)
}

/// 对比结算前后的星球，生成里程碑事件：冰球、各项达标 / 失守、真菌可立足、越过胜利线。
fn milestone_events(before: &PlanetSnapshot, after: &PlanetSnapshot, year: u32) -> Vec<WorldEvent> {
    let mut events = Vec::new();

    if before.temp_c > ICEBALL_TEMP_C && after.temp_c <= ICEBALL_TEMP_C {
        events.push(event(
            year,
            1.0,
            format!(
                "Greenhouse collapse: mean temperature fell to {:.1} C and the planet froze into an iceball.",
                after.temp_c
            ),
            format!(
                "温室效应崩塌：地表均温跌到 {:.1}°C，星球冻成冰球",
                after.temp_c
            ),
        ));
    } else if before.temp_c <= ICEBALL_TEMP_C && after.temp_c > ICEBALL_TEMP_C {
        events.push(event(
            year,
            0.8,
            format!(
                "The iceball is thawing: mean temperature climbed back to {:.1} C.",
                after.temp_c
            ),
            format!("冰球解冻：地表均温回升到 {:.1}°C", after.temp_c),
        ));
    }

    let checklist_before = habitability_checklist(before);
    let checklist_after = habitability_checklist(after);
    for (was, now) in checklist_before.iter().zip(&checklist_after) {
        if !was.met && now.met {
            events.push(event(
                year,
                0.7,
                format!(
                    "{} entered the habitable range ({:.1}).",
                    now.name_en, now.value
                ),
                format!(
                    "达标：{} {:.1}（达标线 {}，宜居 +{:.0}）",
                    now.name_zh, now.value, now.target_zh, now.score
                ),
            ));
        } else if was.met && !now.met {
            events.push(event(
                year,
                0.7,
                format!(
                    "{} left the habitable range ({:.1}).",
                    now.name_en, now.value
                ),
                format!(
                    "失守：{} {:.1}（达标线 {}，宜居 -{:.0}）",
                    now.name_zh, now.value, now.target_zh, now.score
                ),
            ));
        }
    }

    if before.native_biomass > FUNGI_NATIVE_LIMIT && after.native_biomass <= FUNGI_NATIVE_LIMIT {
        events.push(event(
            year,
            0.5,
            format!(
                "Native biomass was suppressed to {:.0}; fungi can now establish.",
                after.native_biomass
            ),
            format!(
                "本土菌群被压到 {:.0}（≤ {FUNGI_NATIVE_LIMIT:.0}）：真菌可以立足了",
                after.native_biomass
            ),
        ));
    }

    let was_won = before.habitability >= HABITABILITY_WIN_THRESHOLD;
    let is_won = after.habitability >= HABITABILITY_WIN_THRESHOLD;
    if !was_won && is_won {
        events.push(event(
            year,
            1.0,
            format!(
                "Habitability reached {:.0}, crossing the win threshold of {HABITABILITY_WIN_THRESHOLD:.0}.",
                after.habitability
            ),
            format!(
                "宜居指数达到 {:.0}，越过胜利线 {HABITABILITY_WIN_THRESHOLD:.0}",
                after.habitability
            ),
        ));
    } else if was_won && !is_won {
        events.push(event(
            year,
            1.0,
            format!(
                "Habitability dropped to {:.0}, back below the win threshold of {HABITABILITY_WIN_THRESHOLD:.0}.",
                after.habitability
            ),
            format!(
                "宜居指数跌回 {:.0}，低于胜利线 {HABITABILITY_WIN_THRESHOLD:.0}",
                after.habitability
            ),
        ));
    }

    events
}

/// 构造一条来自本模块的事实事件。
fn event(turn: u32, memory_weight: f64, fact_en: String, display_zh: String) -> WorldEvent {
    WorldEvent {
        turn,
        source_module: SourceModule::EcoSim,
        fact_en,
        display_zh,
        memory_weight,
    }
}
