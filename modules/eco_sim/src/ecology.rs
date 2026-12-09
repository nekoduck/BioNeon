//! 菌群生态：环境适应度、ATP 能量守恒、逻辑斯蒂增殖、本土生态（Lotka-Volterra 简化）。
//!
//! 方案原文的增殖公式：
//! `Growth = BaseRate * TempFit * RadFit * (1 - ATP_Overload) - NativeCompetition`
//!
//! 在它的基础上补了三项方案正文里描述过的机制：
//! - 逻辑斯蒂饱和：每个菌株的生态位上限为 [`BIOMASS_CAP`]；
//! - 环境胁迫死亡：温度 / 辐射超出耐受区间时按适应度缺口死亡（冻死、热死、辐射致死）；
//! - ATP 饥饿：能耗超出预算时维持代谢入不敷出，“超代谢”设定下一年经历多代，存活率按代数连乘；
//! - 氧气中毒：产甲烷的菌株是严格厌氧菌，和本土菌一样怕氧气，氧气越多越活不下去。

use contracts::{PlanetSnapshot, StrainCategory, StrainSpec};

use crate::genes;

/// 单株 ATP 预算。
pub const ATP_BUDGET: f64 = 10.0;
/// “超代谢合成生物学”设定下一年经历的世代数：ATP 不足时每代按 预算/能耗 的比例存活。
pub const GENERATIONS_PER_YEAR: u32 = 15;
/// 单个菌株的生态位上限（生物量）。
pub const BIOMASS_CAP: f64 = 100.0;
/// 生物量低于该值判定灭绝。
pub const EXTINCT_BELOW: f64 = 1.0;

/// 温度超出耐受区间多少度时适应度归零。
pub const TEMP_TOLERANCE_SPAN_C: f64 = 8.0;
/// 辐射超出抗性多少时适应度归零。
pub const RADIATION_TOLERANCE_SPAN: f64 = 20.0;
/// 完全不适应环境（适应度 0）时每年的死亡比例。
pub const STRESS_MORTALITY: f64 = 0.8;

/// 本土菌群对细菌的竞争系数（每单位本土生物量每年抑制的增长率）。
pub const NATIVE_COMPETITION_BACTERIA: f64 = 0.005;
/// 本土菌群对真菌的竞争系数：真菌扩散慢、抢不过本土菌。
pub const NATIVE_COMPETITION_FUNGI: f64 = 0.04;
/// 病毒的生物量上限 = 宿主生物量 × 该系数。
pub const VIRUS_HOST_YIELD: f64 = 4.0;

/// 本土菌群的内禀增长率。
pub const NATIVE_GROWTH: f64 = 0.3;
/// 本土菌群在开局环境下的承载量。
pub const NATIVE_CAPACITY: f64 = 12.0;
/// 本土菌群是厌氧菌：氧气比本底高出该值时承载量归零 (%)。
pub const NATIVE_O2_TOLERANCE_PCT: f64 = 15.0;
/// 产甲烷的菌株是严格厌氧菌（和本土菌一样）：氧气比本底高出该值时氧气适应度归零 (%)。
pub const METHANOGEN_O2_TOLERANCE_PCT: f64 = 15.0;
/// 本土菌群每年被压制的比例上限。
pub const NATIVE_SUPPRESSION_MAX: f64 = 0.9;

/// 菌株在当前环境下的适应度。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fitness {
    /// 温度适应度 (0-1)。
    pub temp_fit: f64,
    /// 辐射适应度 (0-1)。
    pub rad_fit: f64,
    /// 氧气适应度 (0-1)：只有产甲烷的菌株（严格厌氧）怕氧气，其余恒为 1。
    pub o2_fit: f64,
    /// ATP 过载系数（0 = 预算内；0.2 = 超支 20%）。
    pub atp_overload: f64,
}

impl Fitness {
    pub fn of(strain: &StrainSpec, env: &PlanetSnapshot) -> Self {
        let temp_gap = if env.temp_c < strain.temp_min {
            strain.temp_min - env.temp_c
        } else if env.temp_c > strain.temp_max {
            env.temp_c - strain.temp_max
        } else {
            0.0
        };
        let rad_gap = (env.radiation_idx - strain.radiation_resist).max(0.0);
        Self {
            temp_fit: (1.0 - temp_gap / TEMP_TOLERANCE_SPAN_C).clamp(0.0, 1.0),
            rad_fit: (1.0 - rad_gap / RADIATION_TOLERANCE_SPAN).clamp(0.0, 1.0),
            o2_fit: if is_anaerobe(strain) {
                1.0 - anaerobe_o2_stress(env.o2_pct, METHANOGEN_O2_TOLERANCE_PCT)
            } else {
                1.0
            },
            atp_overload: atp_overload(strain.atp_cost),
        }
    }

    /// 环境适应度 = 温度适应度 × 辐射适应度 × 氧气适应度。
    pub fn environment(&self) -> f64 {
        self.temp_fit * self.rad_fit * self.o2_fit
    }

    /// 代谢活性系数：环境适应度 × (1 - ATP 过载)。
    pub fn metabolic(&self) -> f64 {
        self.environment() * (1.0 - self.atp_overload).max(0.0)
    }
}

/// 严格厌氧的菌株：会产甲烷的（产甲烷古菌，或被病毒改写去产甲烷的本土厌氧菌）。
pub fn is_anaerobe(strain: &StrainSpec) -> bool {
    strain.ch4_delta > 0.0
}

/// 厌氧菌受的氧气毒害 (0-1)：氧气比本底高出 `tolerance_pct` 时为 1。
pub fn anaerobe_o2_stress(o2_pct: f64, tolerance_pct: f64) -> f64 {
    ((o2_pct - crate::atmosphere::O2_BACKGROUND_PCT) / tolerance_pct).clamp(0.0, 1.0)
}

/// ATP 过载系数：超出预算的比例。
pub fn atp_overload(atp_cost: f64) -> f64 {
    ((atp_cost - ATP_BUDGET) / ATP_BUDGET).max(0.0)
}

/// ATP 饥饿下一年的存活比例：(预算 / 能耗)^世代数；能耗在预算内为 1。
pub fn starvation_survival(atp_cost: f64) -> f64 {
    if atp_cost <= ATP_BUDGET {
        return 1.0;
    }
    let per_generation = ATP_BUDGET / atp_cost;
    (0..GENERATIONS_PER_YEAR).fold(1.0, |survival, _| survival * per_generation)
}

/// 菌株的代谢活性：生物量占生态位的比例 × 代谢活性系数。各项代谢产出都按它折算。
pub fn activity(strain: &StrainSpec, fitness: &Fitness) -> f64 {
    strain.biomass / BIOMASS_CAP * fitness.metabolic()
}

/// 本年度导致菌株净减少的主因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitingFactor {
    Starvation,
    /// 温度超出耐受区间（冷或热由引擎结合环境判断）。
    Temperature,
    Radiation,
    /// 氧气中毒（严格厌氧的产甲烷菌）。
    Oxygen,
    NativeCompetition,
    HostShortage,
}

/// 单个菌株一年的增殖结算结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColonyStep {
    pub biomass_after: f64,
    /// 净减少时的主因；净增长时为 `None`。
    pub limiting: Option<LimitingFactor>,
    /// 本年的增殖项（未扣损失）。
    pub growth: f64,
    /// 本年的竞争损失率。
    pub competition: f64,
    /// 本年的环境胁迫死亡率。
    pub stress: f64,
    /// 本年 ATP 饥饿后的存活比例。
    pub starvation_survival: f64,
}

/// 菌株一年的增殖：
/// `B' = B × (1 + growth_rate × TempFit × RadFit × (1 - ATP_Overload) × (1 - B/K) - NativeCompetition - Stress) × ATP 饥饿存活率`。
///
/// - `natives`：回合初的本土生物量；
/// - `hosts`：病毒可感染的宿主生物量（本土菌 + 己方细菌、真菌）；
/// - `sheltered`：方舟营养基质保护的着陆当年，不受本土菌竞争。
pub fn step_colony(
    strain: &StrainSpec,
    fitness: &Fitness,
    natives: f64,
    hosts: f64,
    sheltered: bool,
) -> ColonyStep {
    let biomass = strain.biomass;
    let capacity = match strain.category {
        StrainCategory::Virus => (hosts * VIRUS_HOST_YIELD).min(BIOMASS_CAP),
        _ => BIOMASS_CAP,
    };
    let crowding = if capacity > 0.0 {
        1.0 - biomass / capacity
    } else {
        -1.0
    };
    let base = strain.growth_rate * fitness.metabolic();
    // 超出容量时（宿主不足）按超出比例衰减。
    let growth = if crowding >= 0.0 {
        base * crowding
    } else {
        crowding.max(-1.0) * 0.5
    };

    let competition = if sheltered || genes::native_suppress_rate(strain) > 0.0 {
        0.0
    } else {
        match strain.category {
            StrainCategory::Bacteria => NATIVE_COMPETITION_BACTERIA * natives,
            StrainCategory::Fungi => NATIVE_COMPETITION_FUNGI * natives,
            StrainCategory::Virus => 0.0,
        }
    };
    let stress = STRESS_MORTALITY * (1.0 - fitness.environment());
    let survival = starvation_survival(strain.atp_cost);

    let biomass_after = (biomass * (1.0 + growth - competition - stress)).max(0.0) * survival;
    let limiting = (biomass_after < biomass).then_some({
        if survival < 1.0 {
            LimitingFactor::Starvation
        } else if stress > 0.0 && stress >= competition {
            // 三项适应度里最差的那项是主因。
            if fitness.o2_fit < fitness.temp_fit.min(fitness.rad_fit) {
                LimitingFactor::Oxygen
            } else if fitness.temp_fit <= fitness.rad_fit {
                LimitingFactor::Temperature
            } else {
                LimitingFactor::Radiation
            }
        } else if growth < 0.0 {
            LimitingFactor::HostShortage
        } else {
            LimitingFactor::NativeCompetition
        }
    });
    ColonyStep {
        biomass_after,
        limiting,
        growth,
        competition,
        stress,
        starvation_survival: survival,
    }
}

/// 本土菌群一年的变化：逻辑斯蒂回归承载量（氧气越多承载量越小）减去外来菌的压制。
/// `suppression` 为外来菌当年的压制比例之和。
pub fn step_natives(natives: f64, o2_pct: f64, suppression: f64) -> f64 {
    let o2_stress = anaerobe_o2_stress(o2_pct, NATIVE_O2_TOLERANCE_PCT);
    let capacity = NATIVE_CAPACITY * (1.0 - o2_stress);
    let regrowth = if capacity > 0.0 {
        NATIVE_GROWTH * natives * (1.0 - natives / capacity)
    } else {
        -NATIVE_GROWTH * natives
    };
    let suppressed = natives * suppression.clamp(0.0, NATIVE_SUPPRESSION_MAX);
    (natives + regrowth - suppressed).max(0.0)
}

/// 真菌在本土菌群压力下能净增长的本土生物量上限（真菌底盘增殖率 / 竞争系数）。
pub fn fungi_foothold_natives() -> f64 {
    genes::chassis(StrainCategory::Fungi).growth_rate / NATIVE_COMPETITION_FUNGI
}
