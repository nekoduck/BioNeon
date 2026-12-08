//! 界面文案：枚举的中文名、数值格式化。

use contracts::{
    MutationDirection, PayloadTier, SourceModule, StrainCategory, StrainModifiers, SynthesisOutcome,
};

pub fn category_zh(category: StrainCategory) -> &'static str {
    match category {
        StrainCategory::Bacteria => "细菌",
        StrainCategory::Fungi => "真菌",
        StrainCategory::Virus => "病毒",
    }
}

pub fn category_role_zh(category: StrainCategory) -> &'static str {
    eco_sim::genes::chassis(category).role_zh
}

pub fn tier_zh(tier: PayloadTier) -> &'static str {
    match tier {
        PayloadTier::Probe => "探针",
        PayloadTier::Ark => "方舟",
    }
}

pub fn direction_zh(direction: MutationDirection) -> &'static str {
    match direction {
        MutationDirection::Symbiosis => "共生",
        MutationDirection::Predation => "掠食",
        MutationDirection::RunawayGrowth => "失控繁殖",
        MutationDirection::ParasiticEscape => "寄生逃逸",
    }
}

pub fn direction_blurb(direction: MutationDirection) -> &'static str {
    match direction {
        MutationDirection::Symbiosis => "两个物种开始互相成全",
        MutationDirection::Predation => "有菌株学会了吃掉别人",
        MutationDirection::RunawayGrowth => "繁殖的刹车失灵了",
        MutationDirection::ParasiticEscape => "寄生者挣脱了宿主的约束",
    }
}

pub fn outcome_zh(outcome: SynthesisOutcome) -> &'static str {
    match outcome {
        SynthesisOutcome::Synthesized => "合成成功",
        SynthesisOutcome::RejectedAsCheat => "驳回 · 许愿式词条",
        SynthesisOutcome::RejectedAsImplausible => "驳回 · 不合生物学",
        SynthesisOutcome::Unavailable => "没有产出",
    }
}

pub fn source_zh(source: SourceModule) -> &'static str {
    match source {
        SourceModule::EcoSim => "仿真",
        SourceModule::BioAi => "基因AI",
        SourceModule::EarthAi => "地球",
        SourceModule::Orchestrator => "指挥部",
    }
}

/// 带符号的数值：+1.2 / -0.4。
pub fn signed(value: f64, decimals: usize) -> String {
    if value >= 0.0 {
        format!("+{value:.decimals$}")
    } else {
        format!("{value:.decimals$}")
    }
}

/// 补丁的属性修正，逐项列出非零的。
pub fn modifier_lines(modifiers: &StrainModifiers) -> Vec<(&'static str, f64, bool)> {
    // (名称, 数值, 正数是否有利)
    let items = [
        ("代谢能耗", modifiers.atp_cost, false),
        ("增殖率", modifiers.growth_rate, true),
        ("产氧", modifiers.o2_delta, true),
        ("产甲烷", modifiers.ch4_delta, true),
        ("降毒", modifiers.toxin_clear_rate, true),
        ("抗辐射", modifiers.radiation_resist, true),
        ("耐寒下限", modifiers.temp_min, false),
        ("耐热上限", modifiers.temp_max, true),
        ("变异风险", modifiers.mutation_risk, false),
    ];
    items
        .into_iter()
        .filter(|(_, value, _)| value.abs() > 1e-6)
        .collect()
}

/// 给一份新设计取个默认名：主基因的外号 + 编号。
pub fn suggest_name(category: StrainCategory, genes: &[&str], serial: usize) -> String {
    let nickname = genes
        .first()
        .map(|gene| match *gene {
            "bac_photosynthesis" => "曙光",
            "bac_methanogenesis" => "暖炉",
            "bac_sulfur_oxidation" => "清道夫",
            "bac_antifreeze" => "霜行者",
            "bac_endospore" => "铁甲",
            "bac_rapid_fission" => "疾风",
            "fun_rock_weathering" => "掘岩者",
            "fun_toxin_degradation" => "净化者",
            "fun_radiotrophy" => "噬光者",
            "fun_cryo_mycelium" => "冰丝",
            "fun_mycorrhiza" => "织网者",
            "fun_antibiotic" => "守望者",
            "vir_native_lysis" => "裂解者",
            "vir_hgt_oxygenic" => "改写者",
            "vir_hgt_methanogenic" => "燃烧者",
            "vir_capsid_shield" => "坚壳",
            "vir_lysogeny" => "蛰伏者",
            "vir_gene_lock" => "锁链",
            _ => "拓荒者",
        })
        .unwrap_or(match category {
            StrainCategory::Bacteria => "拓荒者",
            StrainCategory::Fungi => "菌丝",
            StrainCategory::Virus => "幽灵",
        });
    format!("{nickname}-{serial:02}")
}
