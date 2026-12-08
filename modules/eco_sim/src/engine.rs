//! `IEcoSimEngine` 的实现：纯确定性的行星生态与物理仿真。
//!
//! 每年按固定顺序结算（Simulation-before-Evaluation 里的 Code 一侧）：
//! 1. 外部补丁（来自 bio_ai 的突变 / 魔改）改写菌株参数；
//! 2. 按回合初的环境计算各菌株的适应度与代谢活性；
//! 3. 大气：菌群产气 → 大氧化反应 → 温室温度 → 冰盖反照率 → 臭氧屏蔽；
//! 4. 地表：降毒、造土；
//! 5. 本土菌群：逻辑斯蒂回归、氧气毒害、外来菌压制；
//! 6. 菌群：逻辑斯蒂增殖、本土菌竞争、环境胁迫、ATP 饥饿；
//! 7. 宜居指数与事实事件。

use contracts::{
    HABITABILITY_WIN_THRESHOLD, IEcoSimEngine, PayloadTier, PlanetDelta, PlanetSnapshot,
    SourceModule, StrainBiomassDelta, StrainCategory, StrainPatch, StrainSpec, WorldEvent,
};
use serde::{Deserialize, Serialize};

use crate::atmosphere::{Atmosphere, AtmosphereReport, ICEBALL_TEMP_C, MetabolicFlux};
use crate::ecology::{
    self, ATP_BUDGET, BIOMASS_CAP, EXTINCT_BELOW, Fitness, LimitingFactor, fungi_foothold_natives,
};
use crate::genes;
use crate::launch::{self, Landing};
use crate::planet::{habitability, habitability_checklist};
use crate::rng::SimRng;

/// 降毒系数 → 满载菌量时每年降低的毒素（毒素浓度越低降得越慢）。
pub const TOXIN_YIELD: f64 = 1.3;
/// 降毒的半饱和浓度。
pub const TOXIN_HALF_SATURATION: f64 = 20.0;
/// 造土系数 → 满载菌量时每年增加的土壤肥力（越接近 100 越慢）。
pub const SOIL_YIELD: f64 = 1.0;
/// 土壤肥力上限。
pub const SOIL_MAX: f64 = 100.0;
/// 菌量一年下降超过该比例才报事件。
const DECLINE_EVENT_RATIO: f64 = 0.05;

/// 阶段一仿真引擎。全部状态可序列化，随存档保存。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EcoSimEngine {
    planet: PlanetSnapshot,
    atmosphere: Atmosphere,
    /// 在轨菌群；灭绝的保留在表里，`biomass` 为 0。
    colonies: Vec<StrainSpec>,
    /// 本年度由方舟送达、受营养基质保护的菌株 ID。
    sheltered: Vec<String>,
    rng: SimRng,
    /// 投放时产生、等下一次结算一并上报的事件。
    pending_events: Vec<WorldEvent>,
}

/// 一个菌株当年的适应度与活性。
struct ColonyState {
    fitness: Fitness,
    activity: f64,
}

impl EcoSimEngine {
    /// 以给定种子创建一颗开局状态的 Rust-1。
    pub fn new(seed: u64) -> Self {
        let mut planet = PlanetSnapshot::default();
        planet.habitability = habitability(&planet);
        Self {
            atmosphere: Atmosphere::for_planet(&planet),
            planet,
            colonies: Vec::new(),
            sheltered: Vec::new(),
            rng: SimRng::new(seed),
            pending_events: Vec::new(),
        }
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
        colony.temp_max = (colony.temp_max + modifiers.temp_max).max(colony.temp_min);
        colony.mutation_risk = (colony.mutation_risk + modifiers.mutation_risk).clamp(0.0, 1.0);
        event(
            year,
            0.5,
            format!(
                "Strain '{}' ({}) acquired a new trait: {}",
                colony.name, colony.id, patch.fact_en
            ),
            format!(
                "{} 获得性状「{}」：{}",
                colony.name, patch.trait_name_zh, patch.mechanism_zh
            ),
        )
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

    fn active_strains(&self) -> Vec<StrainSpec> {
        self.colonies.clone()
    }

    fn validate_strain_budget(&self, strain: &StrainSpec) -> (bool, f64) {
        (
            strain.atp_cost <= ATP_BUDGET,
            ecology::atp_overload(strain.atp_cost),
        )
    }

    fn deploy_strain(&mut self, strain: StrainSpec, payload_tier: PayloadTier) {
        let year = self.planet.turn;
        let (tier_en, tier_zh) = match payload_tier {
            PayloadTier::Probe => ("A probe", "探针"),
            PayloadTier::Ark => ("An ark", "方舟"),
        };
        let (payload, sheltered) = match launch::land(payload_tier, &mut self.rng) {
            Landing::Crashed => {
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
            Landing::Delivered { biomass, sheltered } => (biomass, sheltered),
        };
        if sheltered && !self.sheltered.contains(&strain.id) {
            self.sheltered.push(strain.id.clone());
        }
        let shelter_zh = if sheltered {
            "，营养基质保护着陆当年不受本土菌竞争"
        } else {
            ""
        };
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
                        "{tier_en} resupplied strain '{}' ({}): biomass {stock_before:.1} -> {:.1}.",
                        colony.name, colony.id, colony.biomass
                    ),
                    format!(
                        "{tier_zh}补给：{} 菌量 {stock_before:.1} → {:.1}{shelter_zh}",
                        colony.name, colony.biomass
                    ),
                ));
            }
            None => {
                self.pending_events.push(event(
                    year,
                    0.3,
                    format!(
                        "{tier_en} delivered strain '{}' ({}) with biomass {payload:.0}.",
                        strain.name, strain.id
                    ),
                    format!(
                        "{tier_zh}着陆：{} 落地，初始菌量 {payload:.0}{shelter_zh}",
                        strain.name
                    ),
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
        let mut events = std::mem::take(&mut self.pending_events);

        // 1. 外部补丁。
        for patch in external_patches.unwrap_or_default() {
            events.push(self.apply_patch(&patch, year));
        }
        let env = self.planet.clone();

        // 2. 按回合初环境计算适应度与活性。
        let states: Vec<ColonyState> = self
            .colonies
            .iter()
            .map(|colony| {
                let fitness = Fitness::of(colony, &env);
                ColonyState {
                    activity: ecology::activity(colony, &fitness),
                    fitness,
                }
            })
            .collect();
        let mut flux = MetabolicFlux::default();
        let mut detox = 0.0;
        let mut soil_building = 0.0;
        let mut suppression = 0.0;
        for (colony, state) in self.colonies.iter().zip(&states) {
            flux.o2 += colony.o2_delta.max(0.0) * state.activity;
            flux.ch4 += colony.ch4_delta.max(0.0) * state.activity;
            detox += colony.toxin_clear_rate * state.activity;
            soil_building += genes::soil_build_rate(colony) * state.activity;
            suppression += genes::native_suppress_rate(colony) * state.activity;
        }

        // 3. 大气。
        let mut planet = env.clone();
        planet.turn = year + 1;
        let report = self.atmosphere.step(&mut planet, flux);
        if let Some(line) = atmosphere_event(year, &report, &env, &planet) {
            events.push(line);
        }

        // 4. 地表：降毒（一级动力学）、造土（趋近上限）。
        let toxin_cleared =
            detox * TOXIN_YIELD * env.toxin_idx / (env.toxin_idx + TOXIN_HALF_SATURATION);
        planet.toxin_idx = (env.toxin_idx - toxin_cleared).max(0.0);
        planet.soil_fertility = (env.soil_fertility
            + soil_building * SOIL_YIELD * (1.0 - env.soil_fertility / SOIL_MAX))
            .min(SOIL_MAX);

        // 5. 本土菌群。
        planet.native_biomass = ecology::step_natives(env.native_biomass, env.o2_pct, suppression);

        // 6. 菌群增殖。
        let hosts = env.native_biomass
            + self
                .colonies
                .iter()
                .filter(|colony| colony.category != StrainCategory::Virus)
                .fold(0.0, |total, colony| total + colony.biomass);
        let mut strain_biomass = Vec::new();
        for (colony, state) in self.colonies.iter_mut().zip(&states) {
            if colony.biomass <= 0.0 {
                continue;
            }
            let before = colony.biomass;
            let sheltered = self.sheltered.contains(&colony.id);
            let step =
                ecology::step_colony(colony, &state.fitness, env.native_biomass, hosts, sheltered);
            colony.biomass = step.biomass_after.min(BIOMASS_CAP);
            if colony.biomass < EXTINCT_BELOW {
                colony.biomass = 0.0;
            }
            if let Some(line) = colony_event(year, colony, before, step.limiting, &env) {
                events.push(line);
            }
            strain_biomass.push(StrainBiomassDelta {
                strain_id: colony.id.clone(),
                before,
                after: colony.biomass,
            });
        }
        self.sheltered.clear();

        // 7. 宜居指数与里程碑。
        planet.habitability = habitability(&planet);
        events.extend(milestone_events(&env, &planet, &self.atmosphere, year));

        let delta = PlanetDelta {
            turn: year,
            temp_c: planet.temp_c - env.temp_c,
            o2_pct: planet.o2_pct - env.o2_pct,
            ch4_pct: planet.ch4_pct - env.ch4_pct,
            toxin_idx: planet.toxin_idx - env.toxin_idx,
            radiation_idx: planet.radiation_idx - env.radiation_idx,
            soil_fertility: planet.soil_fertility - env.soil_fertility,
            native_biomass: planet.native_biomass - env.native_biomass,
            habitability: planet.habitability - env.habitability,
            strain_biomass,
        };
        self.planet = planet;
        (self.planet.clone(), delta, events)
    }
}

/// 当年大气变化的事实说明：谁产了多少气、氧气烧掉多少甲烷、冰盖怎么变。
fn atmosphere_event(
    year: u32,
    report: &AtmosphereReport,
    before: &PlanetSnapshot,
    after: &PlanetSnapshot,
) -> Option<WorldEvent> {
    const NOTICEABLE: f64 = 0.05;
    if report.o2_produced < NOTICEABLE
        && report.ch4_produced < NOTICEABLE
        && report.ch4_oxidized < NOTICEABLE
    {
        return None;
    }
    let mut parts_zh = Vec::new();
    let mut parts_en = Vec::new();
    if report.o2_produced >= NOTICEABLE {
        parts_zh.push(format!("菌群产氧 +{:.1}%", report.o2_produced));
        parts_en.push(format!("strains produced {:.1}% O2", report.o2_produced));
    }
    if report.ch4_produced >= NOTICEABLE {
        parts_zh.push(format!("产甲烷 +{:.1}%", report.ch4_produced));
        parts_en.push(format!("{:.1}% CH4", report.ch4_produced));
    }
    if report.ch4_oxidized >= NOTICEABLE {
        parts_zh.push(format!(
            "氧气烧掉甲烷 {:.1}%（耗氧 {:.1}%，CO2 现为 {:.1}%）",
            report.ch4_oxidized,
            2.0 * report.ch4_oxidized,
            report.co2_after
        ));
        parts_en.push(format!(
            "oxygen burned {:.1}% CH4 (consuming {:.1}% O2; CO2 now {:.1}%)",
            report.ch4_oxidized,
            2.0 * report.ch4_oxidized,
            report.co2_after
        ));
    }
    let ice_zh = format!(
        "冰盖 {:.0}% → {:.0}%",
        report.ice_before * 100.0,
        report.ice_after * 100.0
    );
    Some(event(
        year,
        0.4,
        format!(
            "Atmosphere: {}. Methane {:.1}% -> {:.1}%, mean temperature {:.1} C -> {:.1} C, ice cover {:.0}% -> {:.0}%.",
            parts_en.join(", "),
            before.ch4_pct,
            after.ch4_pct,
            before.temp_c,
            after.temp_c,
            report.ice_before * 100.0,
            report.ice_after * 100.0
        ),
        format!(
            "大气：{}；甲烷净变化 {:+.1}%，均温 {:+.1}°C，{ice_zh}",
            parts_zh.join("，"),
            after.ch4_pct - before.ch4_pct,
            after.temp_c - before.temp_c
        ),
    ))
}

/// 菌株净减少时的事实说明（下降不足 5% 不报）。
fn colony_event(
    year: u32,
    colony: &StrainSpec,
    before: f64,
    limiting: Option<LimitingFactor>,
    env: &PlanetSnapshot,
) -> Option<WorldEvent> {
    let factor = limiting?;
    let after = colony.biomass;
    if after > 0.0 && before - after < before * DECLINE_EVENT_RATIO {
        return None;
    }
    let (cause_en, cause_zh) = match factor {
        LimitingFactor::Starvation => (
            format!(
                "starvation from ATP overload (cost {:.1} > budget {ATP_BUDGET:.0})",
                colony.atp_cost
            ),
            format!(
                "ATP 代谢过载，入不敷出饿死（能耗 {:.1} > 预算 {ATP_BUDGET:.0}）",
                colony.atp_cost
            ),
        ),
        LimitingFactor::Temperature if env.temp_c < colony.temp_min => (
            format!(
                "cold (mean temperature {:.1} C is below its minimum {:.1} C)",
                env.temp_c, colony.temp_min
            ),
            format!(
                "低温冻死（均温 {:.1}°C 低于耐受下限 {:.1}°C）",
                env.temp_c, colony.temp_min
            ),
        ),
        LimitingFactor::Temperature => (
            format!(
                "heat (mean temperature {:.1} C is above its maximum {:.1} C)",
                env.temp_c, colony.temp_max
            ),
            format!(
                "高温热死（均温 {:.1}°C 高于耐受上限 {:.1}°C）",
                env.temp_c, colony.temp_max
            ),
        ),
        LimitingFactor::Radiation => (
            format!(
                "radiation ({:.0} exceeds its resistance {:.0})",
                env.radiation_idx, colony.radiation_resist
            ),
            format!(
                "辐射致死（辐射 {:.0} 高于抗性 {:.0}）",
                env.radiation_idx, colony.radiation_resist
            ),
        ),
        LimitingFactor::Oxygen => (
            format!(
                "oxygen poisoning (O2 {:.1}% is toxic to this strict anaerobe)",
                env.o2_pct
            ),
            format!(
                "氧气中毒（氧气 {:.1}%，产甲烷的菌是严格厌氧菌）",
                env.o2_pct
            ),
        ),
        LimitingFactor::NativeCompetition => (
            format!(
                "outcompeted by native microbes (native biomass {:.1})",
                env.native_biomass
            ),
            format!(
                "被本土菌群挤占（本土生物量 {:.1}，真菌要压到 {:.1} 以下才能立足）",
                env.native_biomass,
                fungi_foothold_natives()
            ),
        ),
        LimitingFactor::HostShortage => (
            "too few hosts to infect".to_owned(),
            "可感染的宿主不足".to_owned(),
        ),
    };
    Some(if after <= 0.0 {
        event(
            year,
            0.9,
            format!(
                "Strain '{}' ({}) went extinct: {cause_en}.",
                colony.name, colony.id
            ),
            format!("{} 灭绝，死因：{cause_zh}", colony.name),
        )
    } else {
        event(
            year,
            0.6,
            format!(
                "Strain '{}' ({}) declined from {before:.1} to {after:.1}: {cause_en}.",
                colony.name, colony.id
            ),
            format!(
                "{} 菌量 {before:.1} → {after:.1}，原因：{cause_zh}",
                colony.name
            ),
        )
    })
}

/// 对比结算前后的星球，生成里程碑事件：冰球、各项达标 / 失守、真菌可立足、越过胜利线。
fn milestone_events(
    before: &PlanetSnapshot,
    after: &PlanetSnapshot,
    atmosphere: &Atmosphere,
    year: u32,
) -> Vec<WorldEvent> {
    let mut events = Vec::new();

    if before.temp_c > ICEBALL_TEMP_C && after.temp_c <= ICEBALL_TEMP_C {
        events.push(event(
            year,
            1.0,
            format!(
                "Greenhouse collapse: methane fell to {:.1}%, mean temperature dropped to {:.1} C, ice covers {:.0}% of the surface. The planet is an iceball.",
                after.ch4_pct,
                after.temp_c,
                atmosphere.ice_cover * 100.0
            ),
            format!(
                "温室效应崩塌：甲烷只剩 {:.1}%，地表均温跌到 {:.1}°C，冰盖覆盖 {:.0}%，星球冻成冰球",
                after.ch4_pct,
                after.temp_c,
                atmosphere.ice_cover * 100.0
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
                    "达标：{} {:.1}（达标线 {}）",
                    now.name_zh, now.value, now.target_zh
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
                    "失守：{} {:.1}（达标线 {}）",
                    now.name_zh, now.value, now.target_zh
                ),
            ));
        }
    }

    let foothold = fungi_foothold_natives();
    if before.native_biomass > foothold && after.native_biomass <= foothold {
        events.push(event(
            year,
            0.5,
            format!(
                "Native biomass fell to {:.1}; fungi can now outgrow native competition.",
                after.native_biomass
            ),
            format!(
                "本土菌群降到 {:.1}（≤ {foothold:.1}）：真菌的增殖开始快过本土菌的挤占",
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
