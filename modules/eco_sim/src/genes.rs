//! 18 个预设基因（细菌 / 真菌 / 病毒各 6 个）与三种底盘的静态参数表（方案规定的数据），以及菌株组装。
//!
//! 基因数值直接对应 `StrainSpec` 的同名字段，组装 = 底盘数值 + 所选基因数值逐项相加。
//! 造土、压制本土菌这两种能力在 `StrainSpec` 里没有数值字段（契约照方案不改），
//! 数值记在基因表里，引擎通过菌株的 `preset_genes` 回查。

use contracts::{StrainCategory, StrainSpec};

/// 底盘：不带任何基因时的基础数值。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chassis {
    pub category: StrainCategory,
    pub name_zh: &'static str,
    pub role_zh: &'static str,
    pub atp_cost: f64,
    pub growth_rate: f64,
    pub radiation_resist: f64,
    pub temp_min: f64,
    pub temp_max: f64,
    pub mutation_risk: f64,
}

/// 三种底盘。抗辐射 80 刚好扛住 Rust-1 的开局辐射，耐温下限 -60°C 刚好是冰球线。
pub static CHASSIS: [Chassis; 3] = [
    Chassis {
        category: StrainCategory::Bacteria,
        name_zh: "细菌",
        role_zh: "大气化工厂 / 拓荒先锋",
        atp_cost: 2.0,
        growth_rate: 0.6,
        radiation_resist: 80.0,
        temp_min: -60.0,
        temp_max: 45.0,
        mutation_risk: 0.10,
    },
    Chassis {
        category: StrainCategory::Fungi,
        name_zh: "真菌",
        role_zh: "土壤工程师 / 生态基建",
        atp_cost: 2.5,
        growth_rate: 0.3,
        radiation_resist: 80.0,
        temp_min: -60.0,
        temp_max: 45.0,
        mutation_risk: 0.05,
    },
    Chassis {
        category: StrainCategory::Virus,
        name_zh: "病毒",
        role_zh: "基因黑客 / 远程热更新",
        atp_cost: 0.5,
        growth_rate: 0.8,
        radiation_resist: 80.0,
        temp_min: -60.0,
        temp_max: 45.0,
        mutation_risk: 0.20,
    },
];

/// 预设基因节点：各数值是叠加到底盘上的增量。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeneNode {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub category: StrainCategory,
    /// 给玩家看的效果说明。
    pub effect_zh: &'static str,
    pub atp_cost: f64,
    pub growth_rate: f64,
    pub o2_delta: f64,
    pub ch4_delta: f64,
    pub toxin_clear_rate: f64,
    pub radiation_resist: f64,
    pub temp_min: f64,
    pub temp_max: f64,
    pub mutation_risk: f64,
    /// 造土速率：满载菌量时每年增加的土壤肥力。`StrainSpec` 没有这个字段，按 `preset_genes` 回查。
    pub soil_build_rate: f64,
    /// 本土菌群压制率：满载菌量时每年清除的本土生物量比例。同上，按 `preset_genes` 回查。
    pub native_suppress_rate: f64,
}

/// 全零的基因模板，各基因只写自己非零的字段。
const BLANK: GeneNode = GeneNode {
    id: "",
    name_zh: "",
    name_en: "",
    category: StrainCategory::Bacteria,
    effect_zh: "",
    atp_cost: 0.0,
    growth_rate: 0.0,
    o2_delta: 0.0,
    ch4_delta: 0.0,
    toxin_clear_rate: 0.0,
    radiation_resist: 0.0,
    temp_min: 0.0,
    temp_max: 0.0,
    mutation_risk: 0.0,
    soil_build_rate: 0.0,
    native_suppress_rate: 0.0,
};

/// 18 个预设基因：每类 6 个，按类别顺序排列。
pub static GENES: [GeneNode; 18] = [
    // ───────────── 细菌 ─────────────
    GeneNode {
        id: "bac_photosynthesis",
        name_zh: "蓝藻光合产氧",
        name_en: "Cyanobacterial photosynthesis",
        category: StrainCategory::Bacteria,
        effect_zh: "持续产氧；氧气会烧掉甲烷，也会毒死严格厌氧的产甲烷菌",
        atp_cost: 3.0,
        o2_delta: 2.5,
        ..BLANK
    },
    GeneNode {
        id: "bac_methanogenesis",
        name_zh: "厌氧产甲烷",
        name_en: "Anaerobic methanogenesis",
        category: StrainCategory::Bacteria,
        effect_zh: "持续产甲烷，增强温室效应；严格厌氧，氧气越多越难活",
        atp_cost: 2.5,
        ch4_delta: 2.5,
        ..BLANK
    },
    GeneNode {
        id: "bac_sulfur_oxidation",
        name_zh: "化能硫氧化",
        name_en: "Chemolithotrophic sulfur oxidation",
        category: StrainCategory::Bacteria,
        effect_zh: "氧化地表硫化物，降低毒素",
        atp_cost: 2.5,
        toxin_clear_rate: 7.0,
        ..BLANK
    },
    GeneNode {
        id: "bac_antifreeze",
        name_zh: "抗冻蛋白",
        name_en: "Antifreeze proteins",
        category: StrainCategory::Bacteria,
        effect_zh: "耐温下限再降 30°C，冰球上也能活",
        atp_cost: 2.0,
        temp_min: -30.0,
        ..BLANK
    },
    GeneNode {
        id: "bac_endospore",
        name_zh: "抗辐射芽孢",
        name_en: "Radiation-resistant endospores",
        category: StrainCategory::Bacteria,
        effect_zh: "抗辐射阈值 +20",
        atp_cost: 2.0,
        radiation_resist: 20.0,
        ..BLANK
    },
    GeneNode {
        id: "bac_rapid_fission",
        name_zh: "极速分裂",
        name_en: "Rapid binary fission",
        category: StrainCategory::Bacteria,
        effect_zh: "增殖率 +0.6，变异风险 +0.15",
        atp_cost: 3.0,
        growth_rate: 0.6,
        mutation_risk: 0.15,
        ..BLANK
    },
    // ───────────── 真菌 ─────────────
    GeneNode {
        id: "fun_rock_weathering",
        name_zh: "菌丝风化造土",
        name_en: "Hyphal rock weathering",
        category: StrainCategory::Fungi,
        effect_zh: "分解岩石，提高土壤肥力",
        atp_cost: 2.5,
        soil_build_rate: 8.0,
        ..BLANK
    },
    GeneNode {
        id: "fun_toxin_degradation",
        name_zh: "毒素与重金属降解",
        name_en: "Toxin and heavy-metal degradation",
        category: StrainCategory::Fungi,
        effect_zh: "降解毒素与重金属，降低毒素",
        atp_cost: 2.5,
        toxin_clear_rate: 7.0,
        ..BLANK
    },
    GeneNode {
        id: "fun_radiotrophy",
        name_zh: "嗜辐射黑色素",
        name_en: "Radiotrophic melanin",
        category: StrainCategory::Fungi,
        effect_zh: "抗辐射阈值 +20",
        atp_cost: 2.0,
        radiation_resist: 20.0,
        ..BLANK
    },
    GeneNode {
        id: "fun_cryo_mycelium",
        name_zh: "嗜寒菌丝",
        name_en: "Psychrophilic mycelium",
        category: StrainCategory::Fungi,
        effect_zh: "耐温下限再降 30°C，冰球上也能活",
        atp_cost: 2.0,
        temp_min: -30.0,
        ..BLANK
    },
    GeneNode {
        id: "fun_mycorrhiza",
        name_zh: "菌根共生网络",
        name_en: "Mycorrhizal network",
        category: StrainCategory::Fungi,
        effect_zh: "增殖率 +0.3",
        atp_cost: 1.5,
        growth_rate: 0.3,
        ..BLANK
    },
    GeneNode {
        id: "fun_antibiotic",
        name_zh: "抗生素分泌",
        name_en: "Antibiotic secretion",
        category: StrainCategory::Fungi,
        effect_zh: "压制本土菌群；自身不怕被本土菌挤占",
        atp_cost: 2.5,
        native_suppress_rate: 0.6,
        ..BLANK
    },
    // ───────────── 病毒 ─────────────
    GeneNode {
        id: "vir_native_lysis",
        name_zh: "本土宿主裂解",
        name_en: "Native-host lysis",
        category: StrainCategory::Virus,
        effect_zh: "裂解本土菌，压制本土菌群",
        atp_cost: 2.0,
        native_suppress_rate: 0.6,
        ..BLANK
    },
    GeneNode {
        id: "vir_hgt_oxygenic",
        name_zh: "水平基因转移·产氧改写",
        name_en: "Horizontal gene transfer: oxygenic rewrite",
        category: StrainCategory::Virus,
        effect_zh: "劫持本土菌产氧；氧气会烧掉甲烷，也会毒死严格厌氧的产甲烷菌",
        atp_cost: 3.5,
        o2_delta: 2.5,
        ..BLANK
    },
    GeneNode {
        id: "vir_hgt_methanogenic",
        name_zh: "水平基因转移·产甲烷改写",
        name_en: "Horizontal gene transfer: methanogenic rewrite",
        category: StrainCategory::Virus,
        effect_zh: "劫持本土厌氧菌产甲烷，增强温室效应；氧气越多越难活",
        atp_cost: 3.0,
        ch4_delta: 2.5,
        ..BLANK
    },
    GeneNode {
        id: "vir_capsid_shield",
        name_zh: "抗辐射衣壳",
        name_en: "Radiation-shielded capsid",
        category: StrainCategory::Virus,
        effect_zh: "抗辐射阈值 +20",
        atp_cost: 2.0,
        radiation_resist: 20.0,
        ..BLANK
    },
    GeneNode {
        id: "vir_lysogeny",
        name_zh: "溶原潜伏",
        name_en: "Lysogenic dormancy",
        category: StrainCategory::Virus,
        effect_zh: "耐温下限再降 30°C，增殖率 -0.2",
        atp_cost: 1.5,
        temp_min: -30.0,
        growth_rate: -0.2,
        ..BLANK
    },
    GeneNode {
        id: "vir_gene_lock",
        name_zh: "靶向基因锁",
        name_en: "Targeted gene lock",
        category: StrainCategory::Virus,
        effect_zh: "变异风险 -0.15",
        atp_cost: 1.5,
        mutation_risk: -0.15,
        ..BLANK
    },
];

/// 不能装进同一株菌的基因对，和不能的理由。
pub static INCOMPATIBLE_GENES: [(&str, &str, &str); 2] = [
    (
        "bac_photosynthesis",
        "bac_methanogenesis",
        "产甲烷菌是严格厌氧菌，同一个细胞里放出的氧气会先毒死它自己的产甲烷酶",
    ),
    (
        "vir_hgt_oxygenic",
        "vir_hgt_methanogenic",
        "同一段改写不能把宿主同时改成产氧和严格厌氧的产甲烷",
    ),
];

/// 两个基因能不能装进同一株菌；不能时给出理由。
pub fn incompatibility(a: &str, b: &str) -> Option<&'static str> {
    INCOMPATIBLE_GENES
        .iter()
        .find(|(x, y, _)| (*x == a && *y == b) || (*x == b && *y == a))
        .map(|(_, _, reason)| *reason)
}

/// 指定类别的底盘。
pub fn chassis(category: StrainCategory) -> &'static Chassis {
    match category {
        StrainCategory::Bacteria => &CHASSIS[0],
        StrainCategory::Fungi => &CHASSIS[1],
        StrainCategory::Virus => &CHASSIS[2],
    }
}

/// 指定类别的 6 个预设基因，顺序固定。
pub fn genes_of(category: StrainCategory) -> Vec<&'static GeneNode> {
    GENES
        .iter()
        .filter(|gene| gene.category == category)
        .collect()
}

/// 按 ID 查基因。
pub fn gene_by_id(id: &str) -> Option<&'static GeneNode> {
    GENES.iter().find(|gene| gene.id == id)
}

/// 用底盘 + 所选预设基因组装一个菌株（`biomass` 为 0，投放后由引擎写入）。
pub fn assemble_strain(
    id: &str,
    name: &str,
    category: StrainCategory,
    gene_ids: &[&str],
) -> Result<StrainSpec, String> {
    let base = chassis(category);
    let mut strain = StrainSpec {
        id: id.to_owned(),
        name: name.to_owned(),
        category,
        preset_genes: Vec::new(),
        custom_mod_text: String::new(),
        atp_cost: base.atp_cost,
        growth_rate: base.growth_rate,
        o2_delta: 0.0,
        ch4_delta: 0.0,
        toxin_clear_rate: 0.0,
        radiation_resist: base.radiation_resist,
        temp_min: base.temp_min,
        temp_max: base.temp_max,
        mutation_risk: base.mutation_risk,
        biomass: 0.0,
    };
    for &gene_id in gene_ids {
        let gene = gene_by_id(gene_id).ok_or_else(|| format!("未知基因：{gene_id}"))?;
        if gene.category != category {
            return Err(format!("基因「{}」不属于{}", gene.name_zh, base.name_zh));
        }
        if strain.preset_genes.iter().any(|picked| picked == gene_id) {
            return Err(format!("基因「{}」重复选择", gene.name_zh));
        }
        for picked in &strain.preset_genes {
            if let Some(reason) = incompatibility(picked, gene_id) {
                let other = gene_by_id(picked).map_or("", |other| other.name_zh);
                return Err(format!(
                    "「{other}」和「{}」不能装进同一株菌：{reason}",
                    gene.name_zh
                ));
            }
        }
        strain.preset_genes.push(gene_id.to_owned());
        strain.atp_cost += gene.atp_cost;
        strain.growth_rate += gene.growth_rate;
        strain.o2_delta += gene.o2_delta;
        strain.ch4_delta += gene.ch4_delta;
        strain.toxin_clear_rate += gene.toxin_clear_rate;
        strain.radiation_resist += gene.radiation_resist;
        strain.temp_min += gene.temp_min;
        strain.temp_max += gene.temp_max;
        strain.mutation_risk += gene.mutation_risk;
    }
    strain.growth_rate = strain.growth_rate.max(0.0);
    strain.radiation_resist = strain.radiation_resist.clamp(0.0, 100.0);
    strain.mutation_risk = strain.mutation_risk.clamp(0.0, 1.0);
    Ok(strain)
}

/// 菌株的造土速率：所带预设基因之和。
pub fn soil_build_rate(strain: &StrainSpec) -> f64 {
    sum_over_genes(strain, |gene| gene.soil_build_rate)
}

/// 菌株的本土菌群压制率：所带预设基因之和。
pub fn native_suppress_rate(strain: &StrainSpec) -> f64 {
    sum_over_genes(strain, |gene| gene.native_suppress_rate)
}

fn sum_over_genes(strain: &StrainSpec, value: impl Fn(&GeneNode) -> f64) -> f64 {
    strain
        .preset_genes
        .iter()
        .filter_map(|id| gene_by_id(id))
        .fold(0.0, |total, gene| total + value(gene))
}
