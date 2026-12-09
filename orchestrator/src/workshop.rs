//! 基因工坊：预设基因目录、组装、起名。数据全部来自阶段一的基因表，这里不另立数值。

use contracts::{GeneInfo, StrainCategory, StrainSpec};
use eco_sim::genes;

/// 18 个预设基因的目录，按细菌 / 真菌 / 病毒各 6 个排列。
pub fn gene_catalog() -> Vec<GeneInfo> {
    genes::GENES
        .iter()
        .map(|gene| GeneInfo {
            id: gene.id.to_owned(),
            name_zh: gene.name_zh.to_owned(),
            category: gene.category,
            effect_zh: gene.effect_zh.to_owned(),
            atp_cost: gene.atp_cost,
        })
        .collect()
}

/// 类别的中文名。
pub fn category_zh(category: StrainCategory) -> &'static str {
    genes::chassis(category).name_zh
}

/// 玩家没起名时的默认名：`细菌·厌氧产甲烷+化能硫氧化`。
fn default_name(category: StrainCategory, gene_ids: &[String]) -> String {
    let gene_names: Vec<&str> = gene_ids
        .iter()
        .filter_map(|id| genes::gene_by_id(id))
        .map(|gene| gene.name_zh)
        .collect();
    format!("{}·{}", category_zh(category), gene_names.join("+"))
}

/// 用底盘和所选预设基因组装一份菌株。基因组合不合法时返回中文原因。
pub fn assemble(
    id: &str,
    name_zh: &str,
    category: StrainCategory,
    gene_ids: &[String],
) -> Result<StrainSpec, String> {
    if gene_ids.is_empty() {
        return Err("至少要选 1 个预设基因".to_owned());
    }
    let name = match name_zh.trim() {
        "" => default_name(category, gene_ids),
        name => name.to_owned(),
    };
    let ids: Vec<&str> = gene_ids.iter().map(String::as_str).collect();
    genes::assemble_strain(id, &name, category, &ids)
}
