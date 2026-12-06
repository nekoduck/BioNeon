//! 火箭投放结算：探针 / 方舟。系数均为硬编码占位值。

use contracts::PayloadTier;

use crate::rng::SimRng;

/// 探针满效率着陆时送达的生物量。
const PROBE_BIOMASS: f64 = 2.0;
/// 探针降落精度差：掉进火山口白给的概率。
const PROBE_CRASH_CHANCE: f64 = 0.2;
/// 探针着陆效率下限（上限为 1）。
const PROBE_MIN_EFFICIENCY: f64 = 0.5;
/// 方舟自带营养基质：送达量大且必定着陆。
const ARK_BIOMASS: f64 = 8.0;

/// 本次发射实际落地存活的生物量；0 表示着陆失败。
pub fn landed_biomass(tier: PayloadTier, rng: &mut SimRng) -> f64 {
    match tier {
        PayloadTier::Probe => {
            if rng.next_f64() < PROBE_CRASH_CHANCE {
                return 0.0;
            }
            let efficiency = PROBE_MIN_EFFICIENCY + (1.0 - PROBE_MIN_EFFICIENCY) * rng.next_f64();
            PROBE_BIOMASS * efficiency
        }
        PayloadTier::Ark => ARK_BIOMASS,
    }
}

/// 载具的 `(英文, 中文)` 称呼。
pub const fn vehicle_label(tier: PayloadTier) -> (&'static str, &'static str) {
    match tier {
        PayloadTier::Probe => ("probe", "小型探针"),
        PayloadTier::Ark => ("ark", "重型生态方舟"),
    }
}
