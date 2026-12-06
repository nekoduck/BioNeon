//! 火箭投放结算：小型探针便宜但易损，重型生态方舟自带营养基质。

use contracts::PayloadTier;

use crate::rng::SimRng;

/// 探针送达的菌量。
pub const PROBE_BIOMASS: f64 = 5.0;
/// 探针降落精度差：着陆坠毁（掉进火山口、撞上岩壁）的概率。
pub const PROBE_CRASH_CHANCE: f64 = 0.2;
/// 方舟送达的菌量。
pub const ARK_BIOMASS: f64 = 20.0;

/// 一发火箭的着陆结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Landing {
    /// 坠毁，什么也没送达。
    Crashed,
    /// 送达的菌量；`sheltered` 表示带营养基质，着陆当年不受本土菌竞争。
    Delivered { biomass: f64, sheltered: bool },
}

/// 结算一发火箭的着陆。只有探针会消耗随机数。
pub fn land(payload_tier: PayloadTier, rng: &mut SimRng) -> Landing {
    match payload_tier {
        PayloadTier::Probe if rng.next_f64() < PROBE_CRASH_CHANCE => Landing::Crashed,
        PayloadTier::Probe => Landing::Delivered {
            biomass: PROBE_BIOMASS,
            sheltered: false,
        },
        PayloadTier::Ark => Landing::Delivered {
            biomass: ARK_BIOMASS,
            sheltered: true,
        },
    }
}
