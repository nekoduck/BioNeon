//! 编排器自己的规则表。方案只说了有这些规则、没给数的地方，数都写在这里：一处可查，一处可改。
//!
//! 胜利线和总回合数是方案给的，在 `contracts` 里；冰球线和 ATP 预算是阶段一的仿真参数，
//! 这里直接引用，不另写一份。

use contracts::{PayloadTier, StrainCategory, StrainSpec};

// ───────────────────────── 发射场 ─────────────────────────

/// 小型探针的发射费（百万美元）：不到方舟的三分之一，但菌量只有方舟的四分之一，还有两成概率坠毁。
pub const PROBE_FEE_MUSD: f64 = 80.0;
/// 重型生态方舟的发射费（百万美元）：开局的 500 M$ 只够一发（方案：“极其昂贵”）。
/// 第 1 回合送完一发还剩 200：第二发要么攒几个回合拨款，要么去找 ApexVC、背上对赌，
/// 要么改用便宜但会坠毁、菌量只有四分之一的探针。先多送一发产甲烷菌加快升温，
/// 产氧蓝藻就得往后拖；20 回合的窗口里，这两件事抢的是同一笔钱。
pub const ARK_FEE_MUSD: f64 = 300.0;

/// 一发火箭的发射费。
pub fn launch_fee(payload_tier: PayloadTier) -> f64 {
    match payload_tier {
        PayloadTier::Probe => PROBE_FEE_MUSD,
        PayloadTier::Ark => ARK_FEE_MUSD,
    }
}

/// 载荷等级的中文名。
pub fn tier_zh(payload_tier: PayloadTier) -> &'static str {
    match payload_tier {
        PayloadTier::Probe => "探针",
        PayloadTier::Ark => "方舟",
    }
}

// ───────────────────────── 记忆归档 ─────────────────────────

/// 每隔几个回合调一次 `prune_long_term_memories`（方案：每 3 回合）。
pub const PRUNE_EVERY_TURNS: u32 = 3;
/// 还没轮到裁剪的近期事件里，记忆权重不低于它的也当作核心记忆传给 `earth_ai`：
/// 否则“两年内”这种短期承诺会赶在下一次裁剪之前到期，原话就找不回来了。
pub const RECENT_MEMORY_WEIGHT: f64 = 0.5;

// ───────────────────────── 败北条件 ─────────────────────────

/// 公众热度 / 政府信任不高于这个数算“崩盘”。
pub const COLLAPSE_LEVEL: f64 = 10.0;
/// 连续崩盘这么多个回合，项目被叫停（方案：连续 3 回合）。
pub const COLLAPSE_TURNS: u32 = 3;

// ───────────────────────── 状态球 ─────────────────────────

/// 宜居指数过了这个数，状态球转成翠绿。
pub const GREEN_HABITABILITY: f64 = 50.0;
/// 在轨工程菌总量过了这个数，状态球从锈红转成紫褐：一株菌铺到承载量的一半。
pub const SPREAD_BIOMASS: f64 = 50.0;

// ───────────────────────── 编排器自己写的事件 ─────────────────────────

/// 各类事件的记忆权重 (0-1)。
pub const LAUNCH_WEIGHT: f64 = 0.2;
pub const COMMERCIAL_RIDER_WEIGHT: f64 = 0.6;
pub const MUTATION_WEIGHT: f64 = 0.8;
pub const ENDING_WEIGHT: f64 = 1.0;

// ───────────────────────── 商业菌株 ─────────────────────────

/// ApexVC 在对赌质询里开出“塞入商业菌株”的条件之后，下一发火箭要捎上的那株菌。
///
/// 方案只给了条件的名字。这里写死一株：参股公司的药用色素蓝藻，产氧（比主线的光合基因弱得多），
/// 变异风险偏高。它跟着玩家的载荷一起落地，之后和别的在轨菌株一样参与推演：
/// 甲烷还没攒够的时候，它产的氧会烧甲烷、给星球降温。
pub const COMMERCIAL_STRAIN_ID: &str = "apex-commercial";
pub const COMMERCIAL_STRAIN_NAME: &str = "ApexVC 药用色素蓝藻";

pub fn commercial_strain() -> StrainSpec {
    StrainSpec {
        id: COMMERCIAL_STRAIN_ID.to_owned(),
        name: COMMERCIAL_STRAIN_NAME.to_owned(),
        category: StrainCategory::Bacteria,
        preset_genes: Vec::new(),
        custom_mod_text: "ApexVC 参股公司的专利菌株，按对赌质询的附加条件随火箭投放".to_owned(),
        atp_cost: 5.0,
        growth_rate: 0.5,
        o2_delta: 0.8,
        ch4_delta: 0.0,
        toxin_clear_rate: 0.0,
        radiation_resist: 80.0,
        temp_min: -60.0,
        temp_max: 45.0,
        mutation_risk: 0.3,
        biomass: 0.0,
    }
}
