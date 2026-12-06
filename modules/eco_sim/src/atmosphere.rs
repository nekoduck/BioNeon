//! 大气与气候：温室温度模型 + 大氧化反应 + 臭氧屏蔽。系数均为硬编码占位值。
//!
//! 数学函数走 `libm`（纯 Rust 实现）而不是 `std`，保证 Windows / Linux / macOS
//! 上的仿真结果比特级一致（跨平台存档与战报回放的前提）。

use crate::planet::RUST_ONE;

/// 甲烷温室系数 k1：`k1 * ln(1 + CH4%)`。
const K_CH4: f64 = 24.0;
/// 二氧化碳温室系数 k2（°C / 百分点）。
const K_CO2: f64 = 1.0;
/// 全球冰封时冰面反照率造成的降温 (°C)。
const ICE_ALBEDO_MAX_C: f64 = 50.0;
/// 低于该温度全球冰封。
const ICE_FULL_TEMP_C: f64 = -30.0;
/// 高于该温度冰盖完全消融。
pub const ICE_FREE_TEMP_C: f64 = -10.0;
/// 低于该温度判定为“冰球”。
pub const ICEBALL_TEMP_C: f64 = -60.0;

/// 大氧化反应速率常数：每回合被氧化的甲烷 = K × O2% × CH4%。
const OXIDATION_K: f64 = 0.02;
/// 化学计量：CH4 + 2 O2 → CO2 + 2 H2O。
const O2_PER_CH4: f64 = 2.0;

/// 氧气达到该占比时臭氧层完全成型。
const OZONE_FULL_O2_PCT: f64 = 16.0;
/// 臭氧层完全成型时屏蔽掉的辐射比例。
const OZONE_MAX_SHIELD: f64 = 0.75;

/// 一步大气化学的结果。
pub struct GasStep {
    pub o2_pct: f64,
    pub ch4_pct: f64,
    pub co2_pct: f64,
    /// 本回合被氧气烧掉的甲烷（百分点）。
    pub oxidized_ch4_pct: f64,
}

/// 大气化学一步：菌群通量入账 → 大氧化反应 → 背景源汇。
///
/// 背景源汇（地质甲烷、光解产氧、风化碳汇）恰好抵消开局的本底氧化量，
/// 所以无人干预的 Rust-1 是稳态。
pub fn step_gases(o2_pct: f64, ch4_pct: f64, co2_pct: f64, o2_flux: f64, ch4_flux: f64) -> GasStep {
    let background = OXIDATION_K * RUST_ONE.o2_pct * RUST_ONE.ch4_pct;
    let o2 = (o2_pct + o2_flux).max(0.0);
    let ch4 = (ch4_pct + ch4_flux).max(0.0);
    let oxidized = (OXIDATION_K * o2 * ch4).min(ch4).min(o2 / O2_PER_CH4);
    GasStep {
        o2_pct: (o2 - O2_PER_CH4 * oxidized + O2_PER_CH4 * background).clamp(0.0, 100.0),
        ch4_pct: (ch4 - oxidized + background).clamp(0.0, 100.0),
        co2_pct: (co2_pct + oxidized - background).clamp(0.0, 100.0),
        oxidized_ch4_pct: oxidized,
    }
}

/// 温室温度模型：`Temp = BaseTemp + k1 * ln(1 + CH4) + k2 * CO2 - AlbedoPenalty`。
///
/// 反照率惩罚取决于上一回合的冰盖，冰盖在 -30°C ~ -10°C 之间陡峭消融，
/// 所以气候有“冰封 / 无冰”两个稳态：温室气体够多会触发融冰跃迁，不够则重新冻回去。
pub fn surface_temp_c(ch4_pct: f64, co2_pct: f64, prev_temp_c: f64) -> f64 {
    base_temp_c() + greenhouse_c(ch4_pct, co2_pct) - albedo_penalty_c(prev_temp_c)
}

/// 臭氧屏蔽：氧气越多，地表辐射越低。
pub fn radiation_idx(o2_pct: f64) -> f64 {
    let ozone =
        ((o2_pct - RUST_ONE.o2_pct) / (OZONE_FULL_O2_PCT - RUST_ONE.o2_pct)).clamp(0.0, 1.0);
    RUST_ONE.radiation_idx * (1.0 - OZONE_MAX_SHIELD * ozone)
}

fn greenhouse_c(ch4_pct: f64, co2_pct: f64) -> f64 {
    K_CH4 * libm::log1p(ch4_pct) + K_CO2 * co2_pct
}

fn albedo_penalty_c(temp_c: f64) -> f64 {
    let ice_cover =
        ((ICE_FREE_TEMP_C - temp_c) / (ICE_FREE_TEMP_C - ICE_FULL_TEMP_C)).clamp(0.0, 1.0);
    ICE_ALBEDO_MAX_C * ice_cover
}

/// 由 Rust-1 开局状态反推的 BaseTemp，使开局恰好是温度公式的不动点。
fn base_temp_c() -> f64 {
    RUST_ONE.temp_c - greenhouse_c(RUST_ONE.ch4_pct, RUST_ONE.co2_pct)
        + albedo_penalty_c(RUST_ONE.temp_c)
}
