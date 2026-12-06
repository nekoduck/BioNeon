//! 目标星球「锈铁荒漠 (Rust-1)」的硬编码定义与宜居度公式。

use contracts::PlanetSnapshot;

/// Rust-1 开局状态：-45°C、甲烷 18%、氧气 0.2%、强紫外辐射、少量地下厌氧硫细菌。
pub const RUST_ONE: PlanetSnapshot = PlanetSnapshot {
    turn: 1,
    temp_c: -45.0,
    o2_pct: 0.2,
    ch4_pct: 18.0,
    co2_pct: 1.0,
    toxin_idx: 65.0,
    radiation_idx: 80.0,
    soil_fertility: 5.0,
    native_biomass: 12.0,
    habitability: 0.0,
};

/// 宜居温度区间 (°C)。
pub const HABITABLE_TEMP_C: (f64, f64) = (5.0, 30.0);
/// 宜居氧气区间 (%)。
pub const HABITABLE_O2_PCT: (f64, f64) = (16.0, 24.0);
/// 毒素达标线（不高于）。
pub const TOXIN_SAFE_IDX: f64 = 20.0;
/// 辐射达标线（不高于）。
pub const RADIATION_SAFE_IDX: f64 = 25.0;
/// 具备表层土壤的肥力线（不低于）。
pub const SOIL_ARABLE: f64 = 40.0;

// 五项权重，合计 100。
const WEIGHT_TEMP: f64 = 30.0;
const WEIGHT_O2: f64 = 30.0;
const WEIGHT_TOXIN: f64 = 15.0;
const WEIGHT_RADIATION: f64 = 10.0;
const WEIGHT_SOIL: f64 = 15.0;

/// 综合宜居度 (0-100)：五项指标各自“从 Rust-1 初始值走到达标线”的进度加权和。
///
/// 开局恒为 0；五项全部达标为 100。
pub fn habitability(planet: &PlanetSnapshot) -> f64 {
    let temp = band_progress(planet.temp_c, RUST_ONE.temp_c, HABITABLE_TEMP_C);
    let o2 = band_progress(planet.o2_pct, RUST_ONE.o2_pct, HABITABLE_O2_PCT);
    let toxin = progress(planet.toxin_idx, RUST_ONE.toxin_idx, TOXIN_SAFE_IDX);
    let radiation = progress(
        planet.radiation_idx,
        RUST_ONE.radiation_idx,
        RADIATION_SAFE_IDX,
    );
    let soil = progress(planet.soil_fertility, RUST_ONE.soil_fertility, SOIL_ARABLE);
    WEIGHT_TEMP * temp
        + WEIGHT_O2 * o2
        + WEIGHT_TOXIN * toxin
        + WEIGHT_RADIATION * radiation
        + WEIGHT_SOIL * soil
}

/// 从初始值 `from` 走向达标线 `to` 的线性进度，钳制到 `[0, 1]`。
fn progress(now: f64, from: f64, to: f64) -> f64 {
    ((now - from) / (to - from)).clamp(0.0, 1.0)
}

/// 落在目标区间内记 1；区间外按“当前偏离 / 初始偏离”线性扣分，钳制到 `[0, 1]`。
fn band_progress(now: f64, initial: f64, (lo, hi): (f64, f64)) -> f64 {
    let distance = |value: f64| {
        if value < lo {
            lo - value
        } else if value > hi {
            value - hi
        } else {
            0.0
        }
    };
    (1.0 - distance(now) / distance(initial)).clamp(0.0, 1.0)
}
