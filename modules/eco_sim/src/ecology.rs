//! 菌群生态：环境适应度、ATP 能量守恒、逻辑斯蒂增长、本土生态。系数均为硬编码占位值。
//!
//! 核心公式（方案原文）：
//! `Growth = BaseRate * TempFit * RadFit * (1 - ATP_Overload) - NativeCompetition`

use contracts::{PlanetSnapshot, StrainCategory, StrainSpec, StrainTraits};

use crate::planet::RUST_ONE;

/// 单株 ATP 预算：能耗不超过它就没有惩罚。
pub const ATP_BUDGET: f64 = 10.0;
/// 超出预算多少 ATP 时过载系数达到 1。
const ATP_OVERLOAD_SPAN: f64 = 4.0;
/// 过载系数达到该值即致命：停止分裂并快速饿死。
pub const LETHAL_OVERLOAD: f64 = 0.5;
/// 全星球可承载的菌群总生物量。
pub const CARRYING_CAPACITY: f64 = 100.0;
/// 生物量低于该值判定灭绝。
pub const EXTINCTION_BIOMASS: f64 = 0.05;

/// 温度超出耐受区间多少度后适应度归零。
const TEMP_TOLERANCE_C: f64 = 15.0;
/// 辐射超出抗性多少后适应度归零。
const RADIATION_TOLERANCE: f64 = 100.0;
/// 本土生物对外来菌的竞争压力（每单位本土生物量）。
const NATIVE_COMPETITION_K: f64 = 0.01;
/// 完全不适应环境时每回合的死亡比例。
const STRESS_MORTALITY: f64 = 0.4;
/// ATP 致命过载时每回合的饿死比例。
const STARVATION_MORTALITY: f64 = 0.95;
/// 真菌的有机质饱和量（土壤 + 本土生物 + 细菌）。
const FUNGI_ORGANIC_SATURATION: f64 = 40.0;
/// 真菌在贫瘠环境下的最低营养系数。
const FUNGI_MIN_NUTRITION: f64 = 0.25;
/// 本土生物每回合向环境容量回归的比例。
const NATIVE_REGROWTH: f64 = 0.3;
/// 氧气比开局高出这么多百分点时，厌氧的本土生物容量归零。
const NATIVE_O2_TOLERANCE_PCT: f64 = 8.0;

/// 回合初的生境观测值：本回合所有菌株都按它结算。
pub struct Habitat {
    pub temp_c: f64,
    pub radiation_idx: f64,
    pub soil_fertility: f64,
    pub native_biomass: f64,
    pub bacteria_biomass: f64,
    /// 细菌 + 真菌：占地盘，也是病毒的宿主。
    pub cellular_biomass: f64,
    pub virus_biomass: f64,
}

impl Habitat {
    pub fn observe(planet: &PlanetSnapshot, strains: &[StrainSpec]) -> Self {
        let biomass_of = |category: StrainCategory| -> f64 {
            strains
                .iter()
                .filter(|s| s.category == category)
                .map(|s| s.biomass)
                .sum()
        };
        let bacteria_biomass = biomass_of(StrainCategory::Bacteria);
        Self {
            temp_c: planet.temp_c,
            radiation_idx: planet.radiation_idx,
            soil_fertility: planet.soil_fertility,
            native_biomass: planet.native_biomass,
            bacteria_biomass,
            cellular_biomass: bacteria_biomass + biomass_of(StrainCategory::Fungi),
            virus_biomass: biomass_of(StrainCategory::Virus),
        }
    }
}

/// 导致菌株衰亡的主导因素，用于生成“一眼看懂死因”的事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitingFactor {
    Starvation,
    Cold,
    Heat,
    Radiation,
    HostLoss,
    Competition,
}

impl LimitingFactor {
    pub const fn zh(self) -> &'static str {
        match self {
            Self::Starvation => "ATP 代谢过载，饿死",
            Self::Cold => "低温冻死",
            Self::Heat => "高温热死",
            Self::Radiation => "辐射致死",
            Self::HostLoss => "宿主不足",
            Self::Competition => "被本土生态挤占",
        }
    }

    pub const fn en(self) -> &'static str {
        match self {
            Self::Starvation => "starved by ATP overload",
            Self::Cold => "frozen by cold",
            Self::Heat => "killed by heat",
            Self::Radiation => "killed by radiation",
            Self::HostLoss => "ran out of hosts",
            Self::Competition => "outcompeted by native life",
        }
    }
}

/// ATP 过载系数 `[0, 1]`：0 = 在预算内，1 = 严重超支。
pub fn atp_overload(atp_cost: f64) -> f64 {
    ((atp_cost - ATP_BUDGET) / ATP_OVERLOAD_SPAN).clamp(0.0, 1.0)
}

/// 温度适应度 `[0, 1]`。
pub fn temp_fit(traits: &StrainTraits, temp_c: f64) -> f64 {
    let outside = if temp_c < traits.temp_min {
        traits.temp_min - temp_c
    } else if temp_c > traits.temp_max {
        temp_c - traits.temp_max
    } else {
        0.0
    };
    (1.0 - outside / TEMP_TOLERANCE_C).clamp(0.0, 1.0)
}

/// 辐射适应度 `[0, 1]`。
pub fn rad_fit(traits: &StrainTraits, radiation_idx: f64) -> f64 {
    let excess = (radiation_idx - traits.radiation_resist).max(0.0);
    (1.0 - excess / RADIATION_TOLERANCE).clamp(0.0, 1.0)
}

/// 综合环境适应度 = 温度适应度 × 辐射适应度。
pub fn fitness(traits: &StrainTraits, habitat: &Habitat) -> f64 {
    temp_fit(traits, habitat.temp_c) * rad_fit(traits, habitat.radiation_idx)
}

/// 菌株本回合的净增长率（生物量按 `× (1 + rate)` 更新）。
pub fn net_growth_rate(strain: &StrainSpec, habitat: &Habitat) -> f64 {
    let traits = &strain.traits;
    let fit = fitness(traits, habitat);
    let overload = atp_overload(traits.atp_cost);
    let starving = overload >= LETHAL_OVERLOAD;

    // 逻辑斯蒂拥挤度：细菌 / 真菌抢地盘；病毒不占地盘，但不能超过宿主池。
    let crowding = match strain.category {
        StrainCategory::Virus => {
            let hosts = habitat.native_biomass + habitat.cellular_biomass;
            habitat.virus_biomass / hosts.max(EXTINCTION_BIOMASS)
        }
        _ => (habitat.cellular_biomass + habitat.native_biomass) / CARRYING_CAPACITY,
    };
    // 真菌扩散慢且依赖有机质。
    let nutrition = match strain.category {
        StrainCategory::Fungi => {
            let organic =
                habitat.soil_fertility + habitat.native_biomass + habitat.bacteria_biomass;
            (organic / FUNGI_ORGANIC_SATURATION).clamp(FUNGI_MIN_NUTRITION, 1.0)
        }
        _ => 1.0,
    };
    // 病毒以本土生物为宿主，不与之竞争。
    let competition = match strain.category {
        StrainCategory::Virus => 0.0,
        _ => NATIVE_COMPETITION_K * habitat.native_biomass,
    };

    let growth = if starving {
        0.0
    } else {
        traits.growth_rate * fit * (1.0 - overload) * nutrition * (1.0 - crowding)
    };
    let stress = STRESS_MORTALITY * (1.0 - fit);
    let starvation = if starving { STARVATION_MORTALITY } else { 0.0 };
    growth - competition - stress - starvation
}

/// 判定菌株衰亡的主导因素。
pub fn limiting_factor(strain: &StrainSpec, habitat: &Habitat) -> LimitingFactor {
    let traits = &strain.traits;
    if atp_overload(traits.atp_cost) >= LETHAL_OVERLOAD {
        return LimitingFactor::Starvation;
    }
    let temp = temp_fit(traits, habitat.temp_c);
    let radiation = rad_fit(traits, habitat.radiation_idx);
    if temp < 1.0 && temp <= radiation {
        return if habitat.temp_c < traits.temp_min {
            LimitingFactor::Cold
        } else {
            LimitingFactor::Heat
        };
    }
    if radiation < 1.0 {
        return LimitingFactor::Radiation;
    }
    match strain.category {
        StrainCategory::Virus => LimitingFactor::HostLoss,
        _ => LimitingFactor::Competition,
    }
}

/// 全体菌株本回合对环境的代谢通量合计。
#[derive(Debug, Default)]
pub struct Flux {
    pub o2: f64,
    pub ch4: f64,
    pub toxin_cleared: f64,
    pub soil_built: f64,
    pub native_suppressed: f64,
}

/// 代谢通量 = 性状系数 × 生物量占满载比例 × 环境适应度。
pub fn metabolic_flux(strains: &[StrainSpec], habitat: &Habitat) -> Flux {
    let mut flux = Flux::default();
    for strain in strains {
        let traits = &strain.traits;
        let activity = strain.biomass / CARRYING_CAPACITY * fitness(traits, habitat);
        flux.o2 += traits.o2_delta * activity;
        flux.ch4 += traits.ch4_delta * activity;
        flux.toxin_cleared += traits.toxin_clear_rate * activity;
        flux.soil_built += traits.soil_build_rate * activity;
        flux.native_suppressed += traits.native_suppress_rate * activity;
    }
    flux
}

/// 本土厌氧生物一步：向环境容量回归（氧气越多容量越小），再扣除外来菌的压制。
pub fn step_native(native_biomass: f64, o2_pct: f64, suppressed: f64) -> f64 {
    let o2_stress = ((o2_pct - RUST_ONE.o2_pct) / NATIVE_O2_TOLERANCE_PCT).clamp(0.0, 1.0);
    let capacity = RUST_ONE.native_biomass * (1.0 - o2_stress);
    (native_biomass + NATIVE_REGROWTH * (capacity - native_biomass) - suppressed).max(0.0)
}
