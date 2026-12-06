//! 18 个预设基础基因节点的静态参数表（细菌 / 真菌 / 病毒各 6 个）与菌株组装。
//! 数值均为硬编码占位值。

use contracts::{StrainCategory, StrainSpec, StrainTraits};
use serde::Serialize;

use GeneTrack::{Control, Metabolism, Resistance, Social};
use StrainCategory::{Bacteria, Fungi, Virus};

/// 技能树四大演化维度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GeneTrack {
    /// 代谢途径（引擎）：吃什么、排什么。
    Metabolism,
    /// 极端抗逆（护甲）：在哪不死。
    Resistance,
    /// 扩散与种间关系（社交）：怎么抢地盘。
    Social,
    /// 基因锁与演化控制（风控）：听不听话。
    Control,
}

impl GeneTrack {
    pub const fn zh(self) -> &'static str {
        match self {
            Metabolism => "代谢途径",
            Resistance => "极端抗逆",
            Social => "种间关系",
            Control => "演化控制",
        }
    }
}

/// 一个预设基因节点。
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GeneNode {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    /// 只能装进同类别菌株的槽位。
    pub category: StrainCategory,
    pub track: GeneTrack,
    /// 给玩家看的效果摘要。
    pub effect_zh: &'static str,
    /// 对菌株性状的加法增量；其中 `atp_cost` 即该基因占用的 ATP。
    pub effects: StrainTraits,
}

const ZERO: StrainTraits = StrainTraits::ZERO;

/// 各类别的底盘菌株（未装任何基因时的基础性状）。
///
/// 世界观设定：底盘已按 Rust-1 的低温与强紫外做过超代谢工程化，落地就能活；
/// 想在更极端的环境里活得好，仍要靠抗逆基因。
pub const fn chassis(category: StrainCategory) -> StrainTraits {
    match category {
        Bacteria => StrainTraits {
            atp_cost: 2.0,
            growth_rate: 0.9,
            radiation_resist: 55.0,
            temp_min: -50.0,
            temp_max: 45.0,
            mutation_risk: 0.10,
            ..ZERO
        },
        Fungi => StrainTraits {
            atp_cost: 2.5,
            growth_rate: 0.7,
            radiation_resist: 60.0,
            temp_min: -50.0,
            temp_max: 40.0,
            mutation_risk: 0.05,
            ..ZERO
        },
        Virus => StrainTraits {
            atp_cost: 0.5,
            growth_rate: 1.2,
            radiation_resist: 45.0,
            temp_min: -55.0,
            temp_max: 50.0,
            mutation_risk: 0.20,
            ..ZERO
        },
    }
}

const fn gene(
    id: &'static str,
    name_zh: &'static str,
    name_en: &'static str,
    category: StrainCategory,
    track: GeneTrack,
    effect_zh: &'static str,
    effects: StrainTraits,
) -> GeneNode {
    GeneNode {
        id,
        name_zh,
        name_en,
        category,
        track,
        effect_zh,
        effects,
    }
}

/// 18 个预设基因节点。
pub static GENE_TABLE: [GeneNode; 18] = [
    // ── 细菌：大气化工厂 / 拓荒先锋 ──
    gene(
        "bac_photosynthesis",
        "蓝藻光合产氧",
        "Oxygenic photosynthesis",
        Bacteria,
        Metabolism,
        "产氧 +12",
        StrainTraits {
            atp_cost: 3.0,
            o2_delta: 12.0,
            ..ZERO
        },
    ),
    gene(
        "bac_methanogenesis",
        "厌氧产甲烷",
        "Methanogenesis",
        Bacteria,
        Metabolism,
        "产甲烷 +6（给冷星球升温）",
        StrainTraits {
            atp_cost: 2.5,
            ch4_delta: 6.0,
            ..ZERO
        },
    ),
    gene(
        "bac_sulfur_oxidation",
        "化能硫氧化",
        "Chemotrophic sulfur oxidation",
        Bacteria,
        Metabolism,
        "降毒 +10",
        StrainTraits {
            atp_cost: 2.5,
            toxin_clear_rate: 10.0,
            ..ZERO
        },
    ),
    gene(
        "bac_antifreeze",
        "抗冻蛋白",
        "Antifreeze proteins",
        Bacteria,
        Resistance,
        "最低存活温度 -25°C",
        StrainTraits {
            atp_cost: 2.0,
            temp_min: -25.0,
            ..ZERO
        },
    ),
    gene(
        "bac_endospore",
        "抗辐射芽孢",
        "Radiation-hardened endospore",
        Bacteria,
        Resistance,
        "抗辐射 +45，增殖 -0.1",
        StrainTraits {
            atp_cost: 2.0,
            radiation_resist: 45.0,
            growth_rate: -0.1,
            ..ZERO
        },
    ),
    gene(
        "bac_rapid_fission",
        "极速分裂",
        "Rapid binary fission",
        Bacteria,
        Social,
        "增殖 +0.6，变异风险 +0.15",
        StrainTraits {
            atp_cost: 3.0,
            growth_rate: 0.6,
            mutation_risk: 0.15,
            ..ZERO
        },
    ),
    // ── 真菌：土壤工程师 / 生态基建 ──
    gene(
        "fun_rock_weathering",
        "菌丝风化造土",
        "Hyphal rock weathering",
        Fungi,
        Metabolism,
        "造土 +12",
        StrainTraits {
            atp_cost: 2.5,
            soil_build_rate: 12.0,
            ..ZERO
        },
    ),
    gene(
        "fun_toxin_degradation",
        "毒素与重金属降解",
        "Toxin and heavy-metal degradation",
        Fungi,
        Metabolism,
        "降毒 +14",
        StrainTraits {
            atp_cost: 2.5,
            toxin_clear_rate: 14.0,
            ..ZERO
        },
    ),
    gene(
        "fun_radiotrophy",
        "嗜辐射黑色素",
        "Radiotrophic melanin",
        Fungi,
        Resistance,
        "抗辐射 +45，增殖 +0.1",
        StrainTraits {
            atp_cost: 2.0,
            radiation_resist: 45.0,
            growth_rate: 0.1,
            ..ZERO
        },
    ),
    gene(
        "fun_cryo_mycelium",
        "嗜寒菌丝",
        "Cryophilic mycelium",
        Fungi,
        Resistance,
        "最低存活温度 -25°C",
        StrainTraits {
            atp_cost: 2.0,
            temp_min: -25.0,
            ..ZERO
        },
    ),
    gene(
        "fun_mycorrhiza",
        "菌根共生网络",
        "Mycorrhizal network",
        Fungi,
        Social,
        "增殖 +0.25，造土 +2",
        StrainTraits {
            atp_cost: 1.5,
            growth_rate: 0.25,
            soil_build_rate: 2.0,
            ..ZERO
        },
    ),
    gene(
        "fun_antibiotic",
        "抗生素分泌",
        "Antibiotic secretion",
        Fungi,
        Social,
        "压制本土生物 +6",
        StrainTraits {
            atp_cost: 2.5,
            native_suppress_rate: 6.0,
            ..ZERO
        },
    ),
    // ── 病毒：基因黑客 / 远程热更新 ──
    gene(
        "vir_native_lysis",
        "本土宿主裂解",
        "Native host lysis",
        Virus,
        Social,
        "压制本土生物 +10",
        StrainTraits {
            atp_cost: 2.0,
            native_suppress_rate: 10.0,
            ..ZERO
        },
    ),
    gene(
        "vir_hgt_oxygenic",
        "水平基因转移·产氧改写",
        "HGT oxygenic rewrite",
        Virus,
        Metabolism,
        "劫持宿主产氧 +8",
        StrainTraits {
            atp_cost: 3.5,
            o2_delta: 8.0,
            ..ZERO
        },
    ),
    gene(
        "vir_hgt_methanogenic",
        "水平基因转移·产甲烷改写",
        "HGT methanogenic rewrite",
        Virus,
        Metabolism,
        "劫持宿主产甲烷 +5",
        StrainTraits {
            atp_cost: 3.0,
            ch4_delta: 5.0,
            ..ZERO
        },
    ),
    gene(
        "vir_capsid_shield",
        "抗辐射衣壳",
        "Radiation-shielded capsid",
        Virus,
        Resistance,
        "抗辐射 +50",
        StrainTraits {
            atp_cost: 2.0,
            radiation_resist: 50.0,
            ..ZERO
        },
    ),
    gene(
        "vir_lysogeny",
        "溶原潜伏",
        "Lysogenic dormancy",
        Virus,
        Resistance,
        "耐温区间向两端各扩 20~30°C，增殖 -0.2",
        StrainTraits {
            atp_cost: 1.5,
            temp_min: -30.0,
            temp_max: 20.0,
            growth_rate: -0.2,
            ..ZERO
        },
    ),
    gene(
        "vir_gene_lock",
        "靶向基因锁",
        "Targeted gene lock",
        Virus,
        Control,
        "变异风险 -0.15",
        StrainTraits {
            atp_cost: 1.5,
            mutation_risk: -0.15,
            ..ZERO
        },
    ),
];

/// 某一类别可选的基因节点（按表内顺序）。
pub fn genes_of(category: StrainCategory) -> impl Iterator<Item = &'static GeneNode> {
    GENE_TABLE
        .iter()
        .filter(move |gene| gene.category == category)
}

/// 用预设基因组装菌株：底盘 + 所选基因增量 → 钳制。
///
/// 校验基础槽位：基因必须存在且与菌株同类别；重复勾选只算一次。
pub fn assemble_strain(
    id: &str,
    name: &str,
    category: StrainCategory,
    gene_ids: &[&str],
) -> Result<StrainSpec, String> {
    let mut traits = chassis(category);
    let mut preset_genes: Vec<String> = Vec::new();
    for &gene_id in gene_ids {
        let Some(gene) = GENE_TABLE.iter().find(|gene| gene.id == gene_id) else {
            return Err(format!("未知基因节点：{gene_id}"));
        };
        if gene.category != category {
            return Err(format!("基因「{}」不属于该类别的槽位", gene.name_zh));
        }
        if preset_genes.iter().any(|picked| picked == gene_id) {
            continue;
        }
        traits = traits.plus(&gene.effects);
        preset_genes.push(gene_id.to_string());
    }
    Ok(StrainSpec {
        id: id.to_string(),
        name: name.to_string(),
        category,
        preset_genes,
        custom_mod_text: String::new(),
        traits: traits.clamped(),
        biomass: 0.0,
    })
}
