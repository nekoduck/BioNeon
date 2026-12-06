//! 大气热力学：温室温度模型、大氧化反应、冰盖反照率、臭氧屏蔽。
//!
//! 方案原文的温室公式：`Temp = BaseTemp + k1 * ln(1 + CH4) + k2 * CO2 - AlbedoPenalty`。
//! 大氧化反应：O2 与 CH4 按速率中和（CH4 + 2 O2 → CO2 + 2 H2O），
//! 没有甲烷来源时，产氧会把甲烷烧光，温室效应崩塌，冰盖扩张、反照率上升，气温骤降成冰球。
//!
//! CO2 与冰盖覆盖率是引擎内部状态：方案的 `PlanetSnapshot` 没有这两个字段，契约不改，
//! 它们的变化通过事件文本告诉玩家。
//!
//! 超越函数只用 `libm`（纯 Rust 实现），保证 Windows / Linux / macOS 上逐位一致。

use contracts::PlanetSnapshot;
use serde::{Deserialize, Serialize};

/// 甲烷温室系数 k1（°C / ln(1 + CH4%)）。
pub const K1_CH4: f64 = 62.0;
/// CO2 温室系数 k2（°C / %）。
pub const K2_CO2: f64 = 0.5;
/// 冰盖全覆盖时的反照率降温 (°C)。
pub const ALBEDO_PENALTY_C: f64 = 30.0;
/// 高于该温度冰盖完全消融。
pub const ICE_FREE_TEMP_C: f64 = 0.0;
/// 低于该温度冰盖全覆盖。
pub const ICE_FULL_TEMP_C: f64 = -60.0;
/// 冰盖每年向平衡覆盖率靠拢的比例。
pub const ICE_RESPONSE: f64 = 0.35;
/// 均温跌到该值及以下即判定冰球。
pub const ICEBALL_TEMP_C: f64 = -60.0;

/// 光化学氧化的速率上限：每年最多烧掉的甲烷 (%)。
pub const OXIDATION_MAX_PCT: f64 = 1.0;
/// 氧化速率对氧气的半饱和常数 (%)。
pub const OXIDATION_K_O2: f64 = 1.0;
/// 氧化速率对甲烷的半饱和常数 (%)。
pub const OXIDATION_K_CH4: f64 = 5.0;
/// 水的光解维持的本底氧气 (%)：低于它的氧气不参与氧化。
pub const O2_BACKGROUND_PCT: f64 = 0.2;
/// CO2 每年被岩石风化吸收的比例。
pub const CO2_SINK: f64 = 0.15;

/// 产氧系数 → 满载菌量时每年产氧 (%)。
pub const O2_YIELD: f64 = 4.0;
/// 光呼吸抑制：氧气达到该值时光合产氧归零 (%)。
pub const O2_PRODUCTION_CEILING: f64 = 28.0;
/// 产甲烷系数 → 满载菌量时每年产甲烷 (%)。
pub const CH4_YIELD: f64 = 4.0;
/// 底物限制：甲烷达到该值时产甲烷归零 (%)。
pub const CH4_PRODUCTION_CEILING: f64 = 40.0;

/// 无臭氧时的地表辐射强度。
pub const RADIATION_UNSHIELDED: f64 = 82.2;
/// 臭氧屏蔽常数：氧气每增加该值，辐射降到原来的一半左右 (%)。
pub const OZONE_K_O2: f64 = 7.2;

/// 大气的内部状态（契约之外）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Atmosphere {
    /// 二氧化碳占比 (%)。
    pub co2_pct: f64,
    /// 冰盖覆盖率 (0-1)。
    pub ice_cover: f64,
    /// 由开局状态反推出的基准温度 BaseTemp (°C)。
    pub base_temp_c: f64,
}

/// 菌群当年对大气的代谢通量。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MetabolicFlux {
    /// 产氧系数 × 活性之和。
    pub o2: f64,
    /// 产甲烷系数 × 活性之和。
    pub ch4: f64,
}

/// 一年大气结算的明细，用于生成“一眼看懂”的事件。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtmosphereReport {
    pub o2_produced: f64,
    pub ch4_produced: f64,
    /// 被氧气烧掉的甲烷 (%)。
    pub ch4_oxidized: f64,
    pub ice_before: f64,
    pub ice_after: f64,
    pub co2_after: f64,
}

/// 冰盖平衡覆盖率：0°C 以上为 0，-60°C 以下为 1，中间线性。
pub fn ice_equilibrium(temp_c: f64) -> f64 {
    ((ICE_FREE_TEMP_C - temp_c) / (ICE_FREE_TEMP_C - ICE_FULL_TEMP_C)).clamp(0.0, 1.0)
}

/// 温室温度模型。
pub fn greenhouse_temp(base_temp_c: f64, ch4_pct: f64, co2_pct: f64, ice_cover: f64) -> f64 {
    base_temp_c + K1_CH4 * libm::log1p(ch4_pct) + K2_CO2 * co2_pct - ALBEDO_PENALTY_C * ice_cover
}

/// 臭氧屏蔽后的地表辐射。
pub fn surface_radiation(o2_pct: f64) -> f64 {
    RADIATION_UNSHIELDED / (1.0 + o2_pct / OZONE_K_O2)
}

impl Atmosphere {
    /// 以开局快照为平衡态初始化：冰盖取开局温度下的平衡覆盖率，BaseTemp 由温室公式反推。
    pub fn for_planet(planet: &PlanetSnapshot) -> Self {
        let co2_pct = 0.0;
        let ice_cover = ice_equilibrium(planet.temp_c);
        let base_temp_c = planet.temp_c - K1_CH4 * libm::log1p(planet.ch4_pct) - K2_CO2 * co2_pct
            + ALBEDO_PENALTY_C * ice_cover;
        Self {
            co2_pct,
            ice_cover,
            base_temp_c,
        }
    }

    /// 推进一年：菌群产气 → 大氧化反应 → CO2 风化 → 温室温度 → 冰盖响应 → 臭氧屏蔽。
    pub fn step(&mut self, planet: &mut PlanetSnapshot, flux: MetabolicFlux) -> AtmosphereReport {
        // 1. 菌群产气，各自受产物抑制。
        let o2_produced =
            flux.o2.max(0.0) * O2_YIELD * (1.0 - planet.o2_pct / O2_PRODUCTION_CEILING).max(0.0);
        let ch4_produced = flux.ch4.max(0.0)
            * CH4_YIELD
            * (1.0 - planet.ch4_pct / CH4_PRODUCTION_CEILING).max(0.0);
        planet.o2_pct += o2_produced;
        planet.ch4_pct += ch4_produced;

        // 2. 大氧化反应：CH4 + 2 O2 → CO2 + 2 H2O，速率按两者的饱和动力学，受化学计量限制。
        let reactive_o2 = (planet.o2_pct - O2_BACKGROUND_PCT).max(0.0);
        let rate = OXIDATION_MAX_PCT * reactive_o2 / (reactive_o2 + OXIDATION_K_O2)
            * planet.ch4_pct
            / (planet.ch4_pct + OXIDATION_K_CH4);
        let ch4_oxidized = rate.min(planet.ch4_pct).min(reactive_o2 / 2.0);
        planet.ch4_pct -= ch4_oxidized;
        planet.o2_pct -= 2.0 * ch4_oxidized;
        self.co2_pct = (self.co2_pct + ch4_oxidized) * (1.0 - CO2_SINK);

        // 3. 温室温度（冰盖取上一年的覆盖率），冰盖再向新温度下的平衡覆盖率靠拢。
        let ice_before = self.ice_cover;
        planet.temp_c = greenhouse_temp(self.base_temp_c, planet.ch4_pct, self.co2_pct, ice_before);
        self.ice_cover += (ice_equilibrium(planet.temp_c) - self.ice_cover) * ICE_RESPONSE;

        // 4. 氧气形成臭氧层，屏蔽紫外辐射。
        planet.radiation_idx = surface_radiation(planet.o2_pct);

        AtmosphereReport {
            o2_produced,
            ch4_produced,
            ch4_oxidized,
            ice_before,
            ice_after: self.ice_cover,
            co2_after: self.co2_pct,
        }
    }
}
