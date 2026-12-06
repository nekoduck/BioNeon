//! 锈铁荒漠 (Rust-1) 的宜居指数：按方案的五个维度（温度、氧气、毒素、辐射、表层土壤）连续计分。
//!
//! 每一项在达标区间内得满分，离开区间后按距离线性扣分，扣到 0 为止。
//! 宜居指数 = 各项得分 × 权重之和 (0-100)。

use contracts::PlanetSnapshot;

/// 温度达标区间 (°C)。
pub const TEMP_BAND_C: (f64, f64) = (5.0, 30.0);
/// 氧气达标区间 (%)。
pub const O2_BAND_PCT: (f64, f64) = (16.0, 24.0);
/// 毒素达标上限。
pub const TOXIN_MAX: f64 = 20.0;
/// 辐射达标上限。
pub const RADIATION_MAX: f64 = 25.0;
/// 表层土壤达标下限。
pub const SOIL_MIN: f64 = 40.0;

/// 五项权重，合计 100。温度与氧气是人类生存的硬条件，权重最大。
pub const TEMP_WEIGHT: f64 = 30.0;
pub const O2_WEIGHT: f64 = 30.0;
pub const TOXIN_WEIGHT: f64 = 15.0;
pub const RADIATION_WEIGHT: f64 = 10.0;
pub const SOIL_WEIGHT: f64 = 15.0;

/// 宜居度的一项评估。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HabitabilityItem {
    pub name_zh: &'static str,
    pub name_en: &'static str,
    /// 达标线的文字描述。
    pub target_zh: &'static str,
    /// 当前值。
    pub value: f64,
    /// 是否在达标区间内。
    pub met: bool,
    /// 得分比例 (0-1)：区间内为 1，区间外按距离线性递减。
    pub satisfaction: f64,
    /// 权重。
    pub weight: f64,
}

impl HabitabilityItem {
    /// 本项计入宜居指数的分数。
    pub fn score(&self) -> f64 {
        self.satisfaction * self.weight
    }
}

/// 区间得分：在 `[low, high]` 内为 1；低于 `low` 时在 `below_span` 内线性降到 0，高于 `high` 时在 `above_span` 内线性降到 0。
fn band_satisfaction(value: f64, low: f64, high: f64, below_span: f64, above_span: f64) -> f64 {
    if value < low {
        (1.0 - (low - value) / below_span).max(0.0)
    } else if value > high {
        (1.0 - (value - high) / above_span).max(0.0)
    } else {
        1.0
    }
}

/// 五项评估：温度、氧气、毒素、辐射、土壤。
pub fn habitability_checklist(planet: &PlanetSnapshot) -> [HabitabilityItem; 5] {
    let item = |name_zh, name_en, target_zh, value, met, satisfaction, weight| HabitabilityItem {
        name_zh,
        name_en,
        target_zh,
        value,
        met,
        satisfaction,
        weight,
    };
    [
        item(
            "温度",
            "Temperature",
            "5~30°C",
            planet.temp_c,
            (TEMP_BAND_C.0..=TEMP_BAND_C.1).contains(&planet.temp_c),
            // 低于 5°C 每冷 1°C 扣 1/15；高于 30°C 每热 1°C 扣 1/15。
            band_satisfaction(planet.temp_c, TEMP_BAND_C.0, TEMP_BAND_C.1, 15.0, 15.0),
            TEMP_WEIGHT,
        ),
        item(
            "氧气",
            "Oxygen",
            "16~24%",
            planet.o2_pct,
            (O2_BAND_PCT.0..=O2_BAND_PCT.1).contains(&planet.o2_pct),
            band_satisfaction(planet.o2_pct, O2_BAND_PCT.0, O2_BAND_PCT.1, 8.0, 8.0),
            O2_WEIGHT,
        ),
        item(
            "毒素",
            "Toxicity",
            "≤ 20",
            planet.toxin_idx,
            planet.toxin_idx <= TOXIN_MAX,
            // 开局 65 → 0 分，20 → 满分。
            band_satisfaction(planet.toxin_idx, f64::NEG_INFINITY, TOXIN_MAX, 1.0, 45.0),
            TOXIN_WEIGHT,
        ),
        item(
            "辐射",
            "Radiation",
            "≤ 25",
            planet.radiation_idx,
            planet.radiation_idx <= RADIATION_MAX,
            // 开局 80 → 0 分，25 → 满分。
            band_satisfaction(
                planet.radiation_idx,
                f64::NEG_INFINITY,
                RADIATION_MAX,
                1.0,
                55.0,
            ),
            RADIATION_WEIGHT,
        ),
        item(
            "土壤",
            "Topsoil",
            "≥ 40",
            planet.soil_fertility,
            planet.soil_fertility >= SOIL_MIN,
            // 开局 5 → 0 分，40 → 满分。
            band_satisfaction(planet.soil_fertility, SOIL_MIN, f64::INFINITY, 35.0, 1.0),
            SOIL_WEIGHT,
        ),
    ]
}

/// 宜居指数 (0-100)。
pub fn habitability(planet: &PlanetSnapshot) -> f64 {
    habitability_checklist(planet)
        .iter()
        .fold(0.0, |total, item| total + item.score())
}
