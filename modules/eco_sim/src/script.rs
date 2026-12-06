//! 锈铁荒漠 (Rust-1) 的硬编码剧本：五条阶梯、达标线、规则常量。
//!
//! 这里没有任何公式。星球的每个数值只能取阶梯上写死的值，
//! 引擎每年只决定“每条阶梯走不走一格、往哪边走”。

use contracts::PlanetSnapshot;

// ───────────────────────── 五条阶梯 ─────────────────────────

/// 温室阶梯：`(甲烷 %, 地表均温 °C)`。
/// 甲烷净增加 → 每年上一格（升温）；甲烷净减少 → 每年下一格（降温）。
pub const GREENHOUSE_LADDER: [(f64, f64); 17] = [
    (1.0, -80.0),
    (2.5, -72.0),
    (4.5, -64.0), // ← 从这一格往下就是冰球
    (7.0, -57.0),
    (9.5, -52.0),
    (12.5, -48.5),
    (15.0, -46.5),
    (16.8, -45.5),
    (18.0, -45.0), // ← 开局
    (20.5, -39.0),
    (23.0, -32.0),
    (25.5, -24.0),
    (28.0, -15.0),
    (30.0, -5.0),
    (32.0, 6.0), // ← 从这一格往上温度达标
    (33.5, 13.0),
    (35.0, 18.0),
];

/// 开局所在的温室阶梯格。
pub const GREENHOUSE_START: usize = 8;

/// 氧气阶梯 (%)：有菌群在产氧 → 每年上一格。第 7 格起氧气达标。
pub const OXYGEN_LADDER: [f64; 10] = [0.2, 2.0, 4.5, 7.0, 9.5, 12.0, 14.5, 17.0, 19.0, 20.0];

/// 辐射随氧气阶梯同步下降（氧气形成臭氧层）。第 7 格起辐射达标。
pub const RADIATION_BY_OXYGEN: [f64; 10] =
    [80.0, 75.0, 68.0, 60.0, 52.0, 44.0, 35.0, 24.0, 21.0, 20.0];

/// 毒素阶梯：有菌群在降毒 → 每年下一格。第 7 格起毒素达标。
pub const TOXIN_LADDER: [f64; 9] = [65.0, 58.0, 51.0, 44.0, 37.0, 30.0, 24.0, 19.0, 15.0];

/// 土壤阶梯：有菌群在造土 → 每年上一格。第 6 格起土壤达标。
pub const SOIL_LADDER: [f64; 9] = [5.0, 10.0, 16.0, 22.0, 28.0, 34.0, 40.0, 45.0, 50.0];

/// 本土菌群阶梯：有菌群在压制本土生态 → 每年下一格。第 2 格起真菌可以立足。
pub const NATIVE_LADDER: [f64; 5] = [12.0, 8.0, 5.0, 3.0, 2.0];

// ───────────────────────── 达标线与宜居度计分 ─────────────────────────

/// 温度达标区间 (°C)。
pub const TEMP_TARGET_C: (f64, f64) = (5.0, 30.0);
/// 氧气达标区间 (%)。
pub const O2_TARGET_PCT: (f64, f64) = (16.0, 24.0);
/// 毒素达标上限。
pub const TOXIN_TARGET_MAX: f64 = 20.0;
/// 辐射达标上限。
pub const RADIATION_TARGET_MAX: f64 = 25.0;
/// 表层土壤达标下限。
pub const SOIL_TARGET_MIN: f64 = 40.0;

/// 五项达标各自的得分，合计 100。宜居指数 = 已达标项的得分之和。
/// 温度 + 氧气 + 辐射 = 80，刚好是胜利线：胜利必然意味着温度和氧气都真的达标。
pub const TEMP_SCORE: f64 = 35.0;
pub const O2_SCORE: f64 = 35.0;
pub const TOXIN_SCORE: f64 = 10.0;
pub const RADIATION_SCORE: f64 = 10.0;
pub const SOIL_SCORE: f64 = 10.0;

/// 宜居度的一项达标检查。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HabitabilityItem {
    pub name_zh: &'static str,
    pub name_en: &'static str,
    /// 达标线的文字描述。
    pub target_zh: &'static str,
    /// 当前值。
    pub value: f64,
    pub met: bool,
    /// 达标后计入宜居指数的分数。
    pub score: f64,
}

/// 五项达标清单：温度、氧气、毒素、辐射、土壤。
pub fn habitability_checklist(planet: &PlanetSnapshot) -> [HabitabilityItem; 5] {
    [
        HabitabilityItem {
            name_zh: "温度",
            name_en: "Temperature",
            target_zh: "5~30°C",
            value: planet.temp_c,
            met: (TEMP_TARGET_C.0..=TEMP_TARGET_C.1).contains(&planet.temp_c),
            score: TEMP_SCORE,
        },
        HabitabilityItem {
            name_zh: "氧气",
            name_en: "Oxygen",
            target_zh: "16~24%",
            value: planet.o2_pct,
            met: (O2_TARGET_PCT.0..=O2_TARGET_PCT.1).contains(&planet.o2_pct),
            score: O2_SCORE,
        },
        HabitabilityItem {
            name_zh: "毒素",
            name_en: "Toxicity",
            target_zh: "≤ 20",
            value: planet.toxin_idx,
            met: planet.toxin_idx <= TOXIN_TARGET_MAX,
            score: TOXIN_SCORE,
        },
        HabitabilityItem {
            name_zh: "辐射",
            name_en: "Radiation",
            target_zh: "≤ 25",
            value: planet.radiation_idx,
            met: planet.radiation_idx <= RADIATION_TARGET_MAX,
            score: RADIATION_SCORE,
        },
        HabitabilityItem {
            name_zh: "土壤",
            name_en: "Topsoil",
            target_zh: "≥ 40",
            value: planet.soil_fertility,
            met: planet.soil_fertility >= SOIL_TARGET_MIN,
            score: SOIL_SCORE,
        },
    ]
}

/// 宜居指数 (0-100)：已达标项的得分之和。
pub fn habitability(planet: &PlanetSnapshot) -> f64 {
    habitability_checklist(planet)
        .iter()
        .filter(|item| item.met)
        .fold(0.0, |total, item| total + item.score)
}

// ───────────────────────── 规则常量 ─────────────────────────

/// 均温跌到该值及以下即冰球。
pub const ICEBALL_TEMP_C: f64 = -60.0;
/// 本土生物量高于该值时，不带压制本土菌基因的真菌无法立足。
pub const FUNGI_NATIVE_LIMIT: f64 = 6.0;
/// 单株 ATP 预算：能耗超过它就入不敷出。
pub const ATP_BUDGET: f64 = 10.0;
/// 单株菌量上限。
pub const BIOMASS_CAP: f64 = 100.0;
/// 菌量低于该值判定灭绝。
pub const EXTINCT_BELOW: f64 = 1.0;
/// ATP 超支时每年的存活比例。
pub const STARVATION_SURVIVAL: f64 = 0.05;
/// 受冻 / 受热 / 受辐射 / 被本土菌挤占时每年的存活比例。
pub const DIE_OFF_SURVIVAL: f64 = 0.2;
/// 探针送达的菌量。
pub const PROBE_BIOMASS: f64 = 5.0;
/// 探针着陆坠毁的概率。
pub const PROBE_CRASH_CHANCE: f64 = 0.2;
/// 方舟送达的菌量。
pub const ARK_BIOMASS: f64 = 20.0;
