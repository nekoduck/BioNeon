//! `IEcoSimEngine` 的阶段一实现：单星球（Rust-1）、全局标量模型、全部系数硬编码。

use contracts::{
    HABITABILITY_WIN_THRESHOLD, IEcoSimEngine, PayloadTier, PlanetDelta, PlanetSnapshot,
    SourceModule, StrainBiomassDelta, StrainCategory, StrainPatch, StrainSpec, WorldEvent,
};
use serde::{Deserialize, Serialize};

use crate::atmosphere;
use crate::ecology::{self, Habitat};
use crate::launch;
use crate::planet::{self, RUST_ONE};
use crate::rng::SimRng;

/// 单回合被氧化的甲烷达到该百分点时，记一条“大氧化”事实。
const NOTABLE_OXIDATION_PCT: f64 = 1.0;
/// 本土生物量跌破该值判定为本土生态崩溃。
const NATIVE_COLLAPSE_BIOMASS: f64 = 1.0;

/// 行星生态与物理仿真引擎。
///
/// 全部状态都在这个结构体里且可序列化：`clone()` 即快照，serde 即存档。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcoSimEngine {
    planet: PlanetSnapshot,
    strains: Vec<StrainSpec>,
    rng: SimRng,
    /// 发射结果等“回合之间”产生的事实，随下一次 `step_turn` 一并交出。
    pending_events: Vec<WorldEvent>,
}

impl EcoSimEngine {
    fn with_seed(seed: u64) -> Self {
        Self {
            planet: RUST_ONE,
            strains: Vec::new(),
            rng: SimRng::new(seed),
            pending_events: Vec::new(),
        }
    }
}

impl Default for EcoSimEngine {
    fn default() -> Self {
        Self::with_seed(0)
    }
}

impl IEcoSimEngine for EcoSimEngine {
    fn init_planet(&mut self, seed: u64) -> PlanetSnapshot {
        *self = Self::with_seed(seed);
        self.planet.clone()
    }

    fn validate_strain_budget(&self, strain: &StrainSpec) -> (bool, f64) {
        let overload = ecology::atp_overload(strain.traits.atp_cost);
        (overload < ecology::LETHAL_OVERLOAD, overload)
    }

    fn deploy_strain(&mut self, mut strain: StrainSpec, payload_tier: PayloadTier) {
        let turn = self.planet.turn;
        let (vehicle_en, vehicle_zh) = launch::vehicle_label(payload_tier);
        let landed = launch::landed_biomass(payload_tier, &mut self.rng);
        if landed <= 0.0 {
            self.pending_events.push(event(
                turn,
                0.6,
                format!(
                    "A {vehicle_en} carrying {} was lost on landing.",
                    label_en(&strain)
                ),
                format!("搭载「{}」的{vehicle_zh}着陆失败，载荷全损。", strain.name),
            ));
            return;
        }
        self.pending_events.push(event(
            turn,
            0.3,
            format!(
                "{} landed via {vehicle_en} with biomass {landed:.1}.",
                label_en(&strain)
            ),
            format!(
                "「{}」经{vehicle_zh}着陆，存活生物量 {landed:.1}。",
                strain.name
            ),
        ));
        // 同一菌株重复发射 = 给已有菌落补充生物量。
        match self
            .strains
            .iter_mut()
            .find(|colony| colony.id == strain.id)
        {
            Some(colony) => colony.biomass += landed,
            None => {
                strain.traits = strain.traits.clamped();
                strain.biomass = landed;
                self.strains.push(strain);
            }
        }
    }

    fn step_turn(
        &mut self,
        external_patches: &[StrainPatch],
    ) -> (PlanetSnapshot, PlanetDelta, Vec<WorldEvent>) {
        let before = self.planet.clone();
        let turn = before.turn;
        let biomass_before: Vec<f64> = self.strains.iter().map(|s| s.biomass).collect();
        let mut events = std::mem::take(&mut self.pending_events);

        // ① 外部补丁（阶段二的魔改 / 突变）：加法修正 → 钳制 → 生效。
        for patch in external_patches {
            let Some(strain) = self
                .strains
                .iter_mut()
                .find(|s| s.id == patch.target_strain_id)
            else {
                continue;
            };
            strain.traits = strain.traits.plus(&patch.modifiers).clamped();
            events.push(event(
                turn,
                0.5,
                format!("{} was patched: {}", label_en(strain), patch.fact_en),
                format!(
                    "「{}」获得性状补丁「{}」：{}",
                    strain.name, patch.name_zh, patch.mechanism_zh
                ),
            ));
        }

        // ② 菌群生态：按回合初的生境结算各菌株净增长。
        let habitat = Habitat::observe(&before, &self.strains);
        for strain in self.strains.iter_mut().filter(|s| s.biomass > 0.0) {
            let rate = ecology::net_growth_rate(strain, &habitat);
            strain.biomass = round6(strain.biomass * (1.0 + rate).max(0.0));
            if strain.biomass < ecology::EXTINCTION_BIOMASS {
                strain.biomass = 0.0;
                let cause = ecology::limiting_factor(strain, &habitat);
                events.push(event(
                    turn,
                    0.8,
                    format!("{} went extinct: {}.", label_en(strain), cause.en()),
                    format!("「{}」已灭绝（{}）。", strain.name, cause.zh()),
                ));
            }
        }

        // ③ 代谢通量 → 大气化学（含大氧化反应）→ 温室温度 → 地表指标。
        let flux = ecology::metabolic_flux(&self.strains, &habitat);
        let gas = atmosphere::step_gases(
            before.o2_pct,
            before.ch4_pct,
            before.co2_pct,
            flux.o2,
            flux.ch4,
        );
        let temp_c = atmosphere::surface_temp_c(gas.ch4_pct, gas.co2_pct, before.temp_c);
        let mut after = PlanetSnapshot {
            turn: turn + 1,
            temp_c: round6(temp_c),
            o2_pct: round6(gas.o2_pct),
            ch4_pct: round6(gas.ch4_pct),
            co2_pct: round6(gas.co2_pct),
            toxin_idx: round6((before.toxin_idx - flux.toxin_cleared).clamp(0.0, 100.0)),
            radiation_idx: round6(atmosphere::radiation_idx(gas.o2_pct)),
            soil_fertility: round6((before.soil_fertility + flux.soil_built).clamp(0.0, 100.0)),
            native_biomass: round6(ecology::step_native(
                before.native_biomass,
                gas.o2_pct,
                flux.native_suppressed,
            )),
            habitability: 0.0,
        };
        after.habitability = round6(planet::habitability(&after));

        // ④ 客观事实事件：只在发生 / 跨越阈值的那一年记录。
        if gas.oxidized_ch4_pct >= NOTABLE_OXIDATION_PCT {
            events.push(event(
                turn,
                0.4,
                format!(
                    "Oxygen burned off {:.1} points of methane; CH4 is now {:.1}%.",
                    gas.oxidized_ch4_pct, after.ch4_pct
                ),
                format!(
                    "大氧化：氧气烧掉了 {:.1} 个百分点的甲烷，甲烷降至 {:.1}%，温室效应减弱。",
                    gas.oxidized_ch4_pct, after.ch4_pct
                ),
            ));
        }
        if crossed_down(before.temp_c, after.temp_c, atmosphere::ICEBALL_TEMP_C) {
            events.push(event(
                turn,
                1.0,
                format!(
                    "Iceball: surface temperature fell to {:.1}C with CH4 at {:.1}%.",
                    after.temp_c, after.ch4_pct
                ),
                format!(
                    "冰球危机：温室效应崩塌，地表均温跌至 {:.1}°C（甲烷仅剩 {:.1}%）。",
                    after.temp_c, after.ch4_pct
                ),
            ));
        }
        if crossed_up(before.temp_c, after.temp_c, atmosphere::ICE_FREE_TEMP_C) {
            events.push(event(
                turn,
                0.9,
                format!(
                    "The ice sheets melted away; surface temperature is {:.1}C.",
                    after.temp_c
                ),
                format!("融冰：冰盖完全消融，地表均温升至 {:.1}°C。", after.temp_c),
            ));
        }
        if crossed_down(
            before.native_biomass,
            after.native_biomass,
            NATIVE_COLLAPSE_BIOMASS,
        ) {
            events.push(event(
                turn,
                0.7,
                "The native anaerobic ecosystem collapsed.".to_string(),
                "本土厌氧生态崩溃。".to_string(),
            ));
        }
        if crossed_up(
            before.habitability,
            after.habitability,
            HABITABILITY_WIN_THRESHOLD,
        ) {
            events.push(event(
                turn,
                1.0,
                format!(
                    "Habitability reached {:.1}, above the target.",
                    after.habitability
                ),
                format!("宜居指数达到 {:.1}，越过宜居线。", after.habitability),
            ));
        }

        // ⑤ 精确变化量 + 落盘。
        let delta = PlanetDelta {
            turn,
            temp_c: round6(after.temp_c - before.temp_c),
            o2_pct: round6(after.o2_pct - before.o2_pct),
            ch4_pct: round6(after.ch4_pct - before.ch4_pct),
            co2_pct: round6(after.co2_pct - before.co2_pct),
            toxin_idx: round6(after.toxin_idx - before.toxin_idx),
            radiation_idx: round6(after.radiation_idx - before.radiation_idx),
            soil_fertility: round6(after.soil_fertility - before.soil_fertility),
            native_biomass: round6(after.native_biomass - before.native_biomass),
            habitability: round6(after.habitability - before.habitability),
            strains: self
                .strains
                .iter()
                .zip(biomass_before)
                .map(|(strain, biomass_was)| StrainBiomassDelta {
                    strain_id: strain.id.clone(),
                    before: biomass_was,
                    after: strain.biomass,
                })
                .collect(),
        };
        self.planet = after.clone();
        (after, delta, events)
    }

    fn strains(&self) -> &[StrainSpec] {
        &self.strains
    }
}

fn event(turn: u32, memory_weight: f64, fact_en: String, display_zh: String) -> WorldEvent {
    WorldEvent {
        turn,
        source_module: SourceModule::EcoSim,
        fact_en,
        display_zh,
        memory_weight,
    }
}

/// 英文事实里对菌株的称呼：只用 ID 与类别，不带玩家起的中文名。
fn label_en(strain: &StrainSpec) -> String {
    let category = match strain.category {
        StrainCategory::Bacteria => "bacteria",
        StrainCategory::Fungi => "fungi",
        StrainCategory::Virus => "virus",
    };
    format!("Strain {} ({category})", strain.id)
}

fn crossed_down(before: f64, after: f64, threshold: f64) -> bool {
    before > threshold && after <= threshold
}

fn crossed_up(before: f64, after: f64, threshold: f64) -> bool {
    before < threshold && after >= threshold
}

/// 状态量统一保留 6 位小数：抹掉浮点尾数噪声，让稳态真的不动、存档与回放数值稳定。
fn round6(value: f64) -> f64 {
    (value * 1e6).round() / 1e6 + 0.0
}
