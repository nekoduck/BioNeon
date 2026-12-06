//! Code 落点逻辑：阈值路由、Jev 档位 → 数值惩罚、LLM 补丁的数值钳制。
//!
//! Jev 只给概率和档位，LLM 只给草稿。数值最终落到多少，由这里的固定规则决定：
//! 玩家写什么 Prompt 都改不了能量守恒。

use contracts::{StrainModifiers, StrainSpec};

/// `is_godmode_cheat` 的拦截线：概率超过它直接驳回（方案定的 0.75）。
pub const GODMODE_REJECT_THRESHOLD: f64 = 0.75;
/// 生物合理性的最低档：低于它（即 1 档“纯魔法”）驳回。
pub const MIN_PLAUSIBILITY: u8 = 2;
/// `ethical_controversy` 超过它时，往事件账本记一条伦理风险。
pub const ETHICS_FLAG_THRESHOLD: f64 = 0.6;
/// 选择压力的唤醒线：概率超过它才调 LLM 发明突变体（方案定的 0.72）。
pub const MUTATION_WAKE_THRESHOLD: f64 = 0.72;
/// 质检拦截线：LLM 产出违背星球事实或提到已灭绝菌株的概率超过它，整条突变作废。
pub const QC_REJECT_THRESHOLD: f64 = 0.5;

// —— 混合突变触发：Code 裁定明显危机 / 明显平静的阈值（见 `facts::PressureFacts::crisis`）。——
// 真实 Jev 判不出“本株在繁荣的危机”的选择压力，这些客观阈值由 Code 拍板，Jev 只管中间地带。
/// 冷崩溃：工程菌死亡比例（%，负数）不高于它。
pub const COLD_CRASH_DIEOFF_PCT: f64 = -30.0;
/// 冷崩溃：一年降温幅度（°C）不高于它。
pub const COLD_CRASH_TEMP_DROP_C: f64 = -3.0;
/// 氧气冲击：氧气一年上升的百分点不低于它。
pub const OXYGEN_SURGE_PCT: f64 = 3.0;
/// 本土菌相对变化（%）不高于它即视为本土崩溃。
pub const NATIVE_COLLAPSE_PCT: f64 = -30.0;
/// 宿主崩溃：本土生物量低于它（接近灭绝）。
pub const HOST_COLLAPSE_NATIVE_FLOOR: f64 = 1.5;
/// 失控升温：一年升温幅度（°C）不低于它。
pub const METHANE_TEMP_RISE_C: f64 = 10.0;
/// 失控升温：当前气温（°C）不低于它。
pub const METHANE_TEMP_FLOOR_C: f64 = 30.0;
/// 大规模死亡：工程菌死亡比例（%，负数）不高于它。
pub const MASS_DIEOFF_PCT: f64 = -40.0;
/// 中间地带下限：工程菌死亡比例（%，负数）不高于它即交给 Jev 判（不足则按明显平静压制）。
pub const MODERATE_DIEOFF_PCT: f64 = -15.0;
/// 中间地带下限：一年降温幅度（°C）不高于它即交给 Jev 判。
pub const MODERATE_TEMP_DROP_C: f64 = -5.0;

/// ATP 惩罚档位（1-5）→ 追加的代谢能耗。
pub const ATP_PENALTY_BY_TIER: [f64; 5] = [0.0, 0.5, 1.0, 2.5, 10.0];
/// 致命档：这一档追加的能耗不小于仿真侧的 ATP 预算（10），任何菌株叠上它总能耗都超出预算，
/// 过不了 `validate_strain_budget`，硬要投放也会饿死。
pub const LETHAL_ATP_TIER: u8 = 5;
/// 基因不稳定档位（1-5）→ 追加的变异风险。
pub const MUTATION_RISK_BY_INSTABILITY: [f64; 5] = [0.0, 0.02, 0.05, 0.10, 0.20];

/// Jev 的 ATP 惩罚档位换算成追加能耗。
pub fn atp_penalty(tier: u8) -> f64 {
    ATP_PENALTY_BY_TIER[tier_index(tier)]
}

/// Jev 的基因不稳定档位换算成追加变异风险。
pub fn mutation_risk_penalty(level: u8) -> f64 {
    MUTATION_RISK_BY_INSTABILITY[tier_index(level)]
}

fn tier_index(tier: u8) -> usize {
    usize::from(tier.clamp(1, 5)) - 1
}

/// 补丁能修正的九个数值字段，与 `StrainModifiers` / `StrainSpec` 的同名字段对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModifierField {
    AtpCost,
    GrowthRate,
    O2Delta,
    Ch4Delta,
    ToxinClearRate,
    RadiationResist,
    TempMin,
    TempMax,
    MutationRisk,
}

impl ModifierField {
    pub const ALL: [Self; 9] = [
        Self::AtpCost,
        Self::GrowthRate,
        Self::O2Delta,
        Self::Ch4Delta,
        Self::ToxinClearRate,
        Self::RadiationResist,
        Self::TempMin,
        Self::TempMax,
        Self::MutationRisk,
    ];

    pub fn name_zh(self) -> &'static str {
        match self {
            Self::AtpCost => "ATP 能耗",
            Self::GrowthRate => "增殖率",
            Self::O2Delta => "产氧系数",
            Self::Ch4Delta => "产甲烷系数",
            Self::ToxinClearRate => "降毒系数",
            Self::RadiationResist => "抗辐射阈值",
            Self::TempMin => "耐温下限",
            Self::TempMax => "耐温上限",
            Self::MutationRisk => "变异风险",
        }
    }

    pub fn name_en(self) -> &'static str {
        match self {
            Self::AtpCost => "ATP cost",
            Self::GrowthRate => "growth rate",
            Self::O2Delta => "O2 output",
            Self::Ch4Delta => "CH4 output",
            Self::ToxinClearRate => "toxin clearance",
            Self::RadiationResist => "radiation resistance",
            Self::TempMin => "minimum temperature",
            Self::TempMax => "maximum temperature",
            Self::MutationRisk => "mutation risk",
        }
    }

    /// LLM 输出 JSON 里的字段名，与 `drafts::ModifiersDraft` 的字段同名。
    pub fn json_key(self) -> &'static str {
        match self {
            Self::AtpCost => "atp_cost",
            Self::GrowthRate => "growth_rate",
            Self::O2Delta => "o2_delta",
            Self::Ch4Delta => "ch4_delta",
            Self::ToxinClearRate => "toxin_clear_rate",
            Self::RadiationResist => "radiation_resist",
            Self::TempMin => "temp_min",
            Self::TempMax => "temp_max",
            Self::MutationRisk => "mutation_risk",
        }
    }

    /// 给 LLM 看的英文释义：这个增量改的是什么、单位、正负号的含义。
    ///
    /// 字段名本身有歧义（例如 `temp_min` 为负是“更耐寒”），不写清楚 LLM 就会把方向说反。
    pub fn meaning_en(self) -> &'static str {
        match self {
            Self::AtpCost => {
                "change to the ATP energy the cell spends to stay alive; positive = costlier"
            }
            Self::GrowthRate => {
                "change to the yearly growth rate (a fraction, e.g. 0.6); positive = grows faster"
            }
            Self::O2Delta => {
                "change to oxygen output; positive = releases more O2, negative = releases less \
                 or consumes it"
            }
            Self::Ch4Delta => {
                "change to methane output; positive = releases more CH4, negative = releases less \
                 or consumes it"
            }
            Self::ToxinClearRate => "change to toxin clearance; positive = clears more toxins",
            Self::RadiationResist => {
                "change to radiation resistance on a 0-100 scale; positive = tougher"
            }
            Self::TempMin => {
                "change to the lowest survivable temperature in C; NEGATIVE = survives colder, \
                 positive = less cold-hardy"
            }
            Self::TempMax => {
                "change to the highest survivable temperature in C; positive = survives hotter"
            }
            Self::MutationRisk => {
                "change to mutation risk (a 0-1 probability); positive = less stable genome"
            }
        }
    }

    /// 补丁里这个字段的增量。
    pub fn of_modifiers(self, modifiers: &StrainModifiers) -> f64 {
        match self {
            Self::AtpCost => modifiers.atp_cost,
            Self::GrowthRate => modifiers.growth_rate,
            Self::O2Delta => modifiers.o2_delta,
            Self::Ch4Delta => modifiers.ch4_delta,
            Self::ToxinClearRate => modifiers.toxin_clear_rate,
            Self::RadiationResist => modifiers.radiation_resist,
            Self::TempMin => modifiers.temp_min,
            Self::TempMax => modifiers.temp_max,
            Self::MutationRisk => modifiers.mutation_risk,
        }
    }

    /// 菌株上这个字段的值。
    pub fn of_strain(self, strain: &StrainSpec) -> f64 {
        match self {
            Self::AtpCost => strain.atp_cost,
            Self::GrowthRate => strain.growth_rate,
            Self::O2Delta => strain.o2_delta,
            Self::Ch4Delta => strain.ch4_delta,
            Self::ToxinClearRate => strain.toxin_clear_rate,
            Self::RadiationResist => strain.radiation_resist,
            Self::TempMin => strain.temp_min,
            Self::TempMax => strain.temp_max,
            Self::MutationRisk => strain.mutation_risk,
        }
    }

    fn slot(self, modifiers: &mut StrainModifiers) -> &mut f64 {
        match self {
            Self::AtpCost => &mut modifiers.atp_cost,
            Self::GrowthRate => &mut modifiers.growth_rate,
            Self::O2Delta => &mut modifiers.o2_delta,
            Self::Ch4Delta => &mut modifiers.ch4_delta,
            Self::ToxinClearRate => &mut modifiers.toxin_clear_rate,
            Self::RadiationResist => &mut modifiers.radiation_resist,
            Self::TempMin => &mut modifiers.temp_min,
            Self::TempMax => &mut modifiers.temp_max,
            Self::MutationRisk => &mut modifiers.mutation_risk,
        }
    }
}

/// 一类补丁里各字段增量的允许区间 `(下限, 上限)`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModifierLimits {
    pub atp_cost: (f64, f64),
    pub growth_rate: (f64, f64),
    pub o2_delta: (f64, f64),
    pub ch4_delta: (f64, f64),
    pub toxin_clear_rate: (f64, f64),
    pub radiation_resist: (f64, f64),
    pub temp_min: (f64, f64),
    pub temp_max: (f64, f64),
    pub mutation_risk: (f64, f64),
}

impl ModifierLimits {
    pub fn range(&self, field: ModifierField) -> (f64, f64) {
        match field {
            ModifierField::AtpCost => self.atp_cost,
            ModifierField::GrowthRate => self.growth_rate,
            ModifierField::O2Delta => self.o2_delta,
            ModifierField::Ch4Delta => self.ch4_delta,
            ModifierField::ToxinClearRate => self.toxin_clear_rate,
            ModifierField::RadiationResist => self.radiation_resist,
            ModifierField::TempMin => self.temp_min,
            ModifierField::TempMax => self.temp_max,
            ModifierField::MutationRisk => self.mutation_risk,
        }
    }
}

/// 玩家魔改补丁的区间。
///
/// 增益的上限不超过对应的预设基因（例如预设产氧基因是 +2.5，自由魔改最多 +1.5），
/// 并且至少追加 0.3 的 ATP 能耗：没有免费的性状。
pub const SYNTHESIS_LIMITS: ModifierLimits = ModifierLimits {
    atp_cost: (0.3, 6.0),
    growth_rate: (-0.5, 0.4),
    o2_delta: (-1.5, 1.5),
    ch4_delta: (-1.5, 1.5),
    toxin_clear_rate: (-3.0, 4.0),
    radiation_resist: (-20.0, 20.0),
    temp_min: (-25.0, 15.0),
    temp_max: (-15.0, 25.0),
    mutation_risk: (-0.15, 0.30),
};

/// 涌现突变补丁的区间：和魔改相同，只是允许能耗下降（共生分担代谢、基因组精简）。
pub const MUTATION_LIMITS: ModifierLimits = ModifierLimits {
    atp_cost: (-1.0, 6.0),
    ..SYNTHESIS_LIMITS
};

/// 一次钳制的记录。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClampNote {
    pub field: ModifierField,
    /// LLM 草稿里的增量。
    pub raw: f64,
    /// 钳制后的增量。
    pub clamped: f64,
}

/// 把 LLM 草稿的属性修正钳进区间，返回钳制后的修正和被改动的字段。
pub fn clamp_modifiers(
    raw: &StrainModifiers,
    limits: &ModifierLimits,
) -> (StrainModifiers, Vec<ClampNote>) {
    let mut clamped = *raw;
    let mut notes = Vec::new();
    for field in ModifierField::ALL {
        let (low, high) = limits.range(field);
        let before = field.of_modifiers(raw);
        let after = before.clamp(low, high);
        if after != before {
            *field.slot(&mut clamped) = after;
            notes.push(ClampNote {
                field,
                raw: before,
                clamped: after,
            });
        }
    }
    (clamped, notes)
}

/// 把属性修正加到菌株上。取值规则与 `eco_sim` 在轨打补丁时一致：
/// 能耗、增殖率、降毒系数不为负，抗辐射限制在 0~100，变异风险限制在 0~1，耐温上限不低于下限。
pub fn apply_modifiers(base: &StrainSpec, modifiers: &StrainModifiers) -> StrainSpec {
    let temp_min = base.temp_min + modifiers.temp_min;
    StrainSpec {
        atp_cost: (base.atp_cost + modifiers.atp_cost).max(0.0),
        growth_rate: (base.growth_rate + modifiers.growth_rate).max(0.0),
        o2_delta: base.o2_delta + modifiers.o2_delta,
        ch4_delta: base.ch4_delta + modifiers.ch4_delta,
        toxin_clear_rate: (base.toxin_clear_rate + modifiers.toxin_clear_rate).max(0.0),
        radiation_resist: (base.radiation_resist + modifiers.radiation_resist).clamp(0.0, 100.0),
        temp_min,
        temp_max: (base.temp_max + modifiers.temp_max).max(temp_min),
        mutation_risk: (base.mutation_risk + modifiers.mutation_risk).clamp(0.0, 1.0),
        ..base.clone()
    }
}
