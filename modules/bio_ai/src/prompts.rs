//! 请求组装：英文 state 切片、Jev 问题集、LLM 任务指令。
//!
//! 玩家界面和 LLM 的输出用中文；传给 Jev 的 state 和问题一律是精简英文，只带当前判断必需的字段。
//! 基因魔改的五个问题照搬方案里的 Jev Fan-Out 样例。

use contracts::{GeneJevVerdict, MutationDirection, PlanetSnapshot, StrainCategory, StrainSpec};

use crate::facts::{Crisis, PressureFacts};
use crate::policy::{self, ModifierField, ModifierLimits};
use crate::ports::{AiState, JevQuestion, JevRequest, LlmRequest, LlmTask};

/// state 的键和问题的键：流水线写入、读取，剧本 AI 也按它们取数，共用一份。
pub mod keys {
    // —— state：基因魔改 ——
    /// 玩家的中文原文，只给 LLM，不进 Jev。
    pub const PLAYER_IDEA_ZH: &str = "player_idea_zh";
    pub const BASE_ORGANISM: &str = "base_organism";
    pub const PLANET_CONTEXT: &str = "planet_context";
    /// 玩家脑洞的英文摘要。
    pub const PROPOSAL: &str = "player_modification_proposal";
    pub const JEV_ATP_PENALTY_TIER: &str = "jev_atp_penalty_tier";
    pub const JEV_MUTATION_INSTABILITY: &str = "jev_mutation_instability";

    // —— state：突变压力（Code 先算好的事实） ——
    pub const TURN: &str = "turn";
    pub const PLANET_DELTA: &str = "planet_delta";
    pub const TEMP_C: &str = "temp_c";
    pub const TEMP_CHANGE_C: &str = "temp_change_c";
    pub const O2_PCT: &str = "o2_pct";
    pub const O2_CHANGE: &str = "o2_change";
    pub const CH4_PCT: &str = "ch4_pct";
    pub const CH4_CHANGE: &str = "ch4_change";
    pub const NATIVE_BIOMASS: &str = "native_biomass";
    pub const NATIVE_CHANGE_PCT: &str = "native_change_pct";
    pub const ENGINEERED_BIOMASS: &str = "engineered_biomass";
    pub const ENGINEERED_CHANGE_PCT: &str = "engineered_change_pct";
    pub const LIVING_STRAINS: &str = "living_strains";
    pub const EXTINCT_STRAINS: &str = "extinct_strains";
    pub const MOST_DECLINED_STRAIN: &str = "most_declined_strain_id";
    pub const TOP_O2_PRODUCER: &str = "top_o2_producer_id";
    pub const TOP_CH4_PRODUCER: &str = "top_ch4_producer_id";
    pub const VIRUS_STRAIN: &str = "virus_strain_id";
    pub const LARGEST_CELLULAR_STRAIN: &str = "largest_cellular_strain_id";
    pub const JEV_MUTATION_DIRECTION: &str = "jev_mutation_direction";
    pub const JEV_COLLAPSE_RISK: &str = "jev_collapse_risk";
    /// Code 的危机裁定（英文），只给发明突变的 LLM 作叙事落点。
    pub const DECISIVE_PRESSURE: &str = "decisive_pressure";
    /// 活着的菌株的当前数值，只给发明突变的 LLM 作补丁量级参照。
    pub const LIVING_STRAIN_TRAITS: &str = "living_strain_traits";
    /// LLM 发明的突变事件的英文事实，送 Jev 质检。
    pub const MUTATION_EVENT: &str = "mutation_event";

    // —— 问题：基因魔改 ——
    pub const IS_GODMODE_CHEAT: &str = "is_godmode_cheat";
    pub const SCIENTIFIC_PLAUSIBILITY: &str = "scientific_plausibility";
    pub const ATP_PENALTY_TIER: &str = "atp_penalty_tier";
    pub const MUTATION_INSTABILITY: &str = "mutation_instability";
    pub const ETHICAL_CONTROVERSY: &str = "ethical_controversy";

    // —— 问题：突变压力与质检 ——
    pub const ESCALATE_MUTATION: &str = "escalate_ecological_mutation";
    pub const MUTATION_DIRECTION: &str = "mutation_direction";
    pub const COLLAPSE_RISK: &str = "collapse_risk";
    pub const CONTRADICTS_PLANET_FACTS: &str = "contradicts_planet_facts";
    pub const MENTIONS_EXTINCT_SPECIES: &str = "mentions_extinct_species";
}

/// 基因魔改三道打分题的档位数（1-5）。
pub const GENE_SCORE_LEVELS: u8 = 5;
/// 生态崩溃风险的档位数（1-10）。
pub const COLLAPSE_RISK_LEVELS: u8 = 10;

/// 突变方向的 Choice 选项，与 [`MutationDirection`] 一一对应。
pub const DIRECTIONS: [(&str, MutationDirection); 4] = [
    ("symbiosis", MutationDirection::Symbiosis),
    ("predation", MutationDirection::Predation),
    ("runaway_growth", MutationDirection::RunawayGrowth),
    ("parasitic_escape", MutationDirection::ParasiticEscape),
];
/// “无”：Jev 认为不会出现突变。
pub const DIRECTION_NONE: &str = "none";

/// Choice 选项 → 突变方向；“无”或认不出的选项为 `None`。
pub fn direction_from_choice(choice: &str) -> Option<MutationDirection> {
    DIRECTIONS
        .iter()
        .find(|(name, _)| *name == choice)
        .map(|(_, direction)| *direction)
}

/// 突变方向 → Choice 选项。
pub fn direction_choice(direction: MutationDirection) -> &'static str {
    DIRECTIONS
        .iter()
        .find(|(_, candidate)| *candidate == direction)
        .map_or(DIRECTION_NONE, |(name, _)| name)
}

/// LLM 输出字段的英文说明。
///
/// 任务指令和结构化输出的 JSON Schema（`live::schema`）共用这一份：约束写在字段上，
/// 两处说法不会打架。散文字段一律定性描述，不写性状数字——数值归 Code 管，
/// 钳制和 Jev 惩罚都在 LLM 之后才落定，散文里的数字注定对不上最终面板。
pub mod field_docs {
    /// 每个任务指令开头的语言规则。字段说明本身是英文写的，不把语言要求单独讲清楚，
    /// 模型容易跟着说明的语言把中文字段写成英文。
    pub const LANGUAGE_RULE: &str = "Language rule: every field whose name ends in _zh must be \
        written entirely in Simplified Chinese (简体中文) with full-width Chinese punctuation \
        (，。：；); strain ids may appear as-is. Every field whose name ends in _en must be in \
        English.";
    pub const SUMMARY_EN: &str = "One concise English sentence that keeps every claimed \
        capability and every stated cost or trade-off of the player's idea, and adds nothing.";
    // `_zh` 字段的说明用中文写：说明的语言就是内容的语言，模型不会被英文说明带成英文。
    pub const TRAIT_NAME_ZH: &str = "用简体中文写：性状的简短名称。";
    pub const MECHANISM_ZH: &str = "用简体中文写，最多两句：这个性状如何起作用、细胞为此付出什么代价。只做定性描述，不写性状数值。";
    pub const HIDDEN_SIDE_EFFECT_ZH: &str =
        "用简体中文写，只写一句：恰好一个玩家没有要求的生态副作用。只做定性描述，不写性状数值。";
    pub const PATCH_FACT_EN: &str = "One English clause starting with a past-tense verb that \
        states what the trait does; its direction must agree with the modifiers.";
    pub const TARGET_STRAIN_ID: &str =
        "Id of the living strain this patch changes, exactly as listed in living_strains.";
    pub const MODIFIERS: &str = "Additive deltas on the strain's current values. Give all nine \
        fields; write 0 for every trait the patch leaves unchanged.";
    pub const MUTATION_NAME_ZH: &str = "用简体中文写：突变体或生态事件的简短名称。";
    pub const DESCRIPTION_ZH: &str = "用简体中文写，最多三句。故事以 decisive_pressure 为落点，\
        其他变化按实际大小如实描述，不夸大。不写性状数值；星球事实可以照 state 原样引用。\
        只写这颗星球上发生的事，不提玩家、游戏或规则。";
    pub const MUTATION_FACT_EN: &str =
        "One English sentence stating the event, consistent with the planetary facts.";
    pub const PATCHES: &str = "One patch per living strain the event changes.";
}

/// 一个修正字段给 LLM 看的完整说明：含义、单位、正负号，以及 Code 会钳到的区间。
///
/// 区间直接取自 `policy` 的钳制表，不另抄一份：LLM 知道边界，草稿就落在边界内，
/// 散文与最终数值不会因为事后钳制而脱节。
pub fn modifier_doc_en(field: ModifierField, limits: &ModifierLimits) -> String {
    let (low, high) = limits.range(field);
    format!(
        "{}. Allowed {low:+} to {high:+}; the game clamps anything outside.",
        field.meaning_en()
    )
}

/// 九个修正字段的说明清单，每行一个。
fn modifier_list_en(limits: &ModifierLimits) -> String {
    ModifierField::ALL
        .iter()
        .map(|field| {
            format!(
                "    - {}: {}",
                field.json_key(),
                modifier_doc_en(*field, limits)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 字段清单，每行一个“- 名字: 说明”。
fn field_list(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(name, doc)| format!("- {name}: {doc}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn summarize_instruction() -> String {
    format!(
        "Rewrite the player's Chinese gene-modification idea in English.\nOutput JSON fields:\n{}",
        field_list(&[("summary_en", field_docs::SUMMARY_EN)])
    )
}

fn design_patch_instruction() -> String {
    format!(
        "You are the lead synthetic biologist of a terraforming program. Turn the approved \
         proposal into ONE trait patch for the base organism, whose current values are in \
         base_organism. Every benefit must carry a metabolic cost.\n{}\nOutput JSON fields:\n{}\n\
         Modifier fields:\n{}",
        field_docs::LANGUAGE_RULE,
        field_list(&[
            ("trait_name_zh", field_docs::TRAIT_NAME_ZH),
            ("mechanism_zh", field_docs::MECHANISM_ZH),
            ("hidden_side_effect_zh", field_docs::HIDDEN_SIDE_EFFECT_ZH),
            ("fact_en", field_docs::PATCH_FACT_EN),
            ("modifiers", field_docs::MODIFIERS),
        ]),
        modifier_list_en(&policy::SYNTHESIS_LIMITS),
    )
}

fn invent_mutation_instruction() -> String {
    format!(
        "Invent ONE concrete emergent mutant or ecological event driven by this year's \
         selection pressure, in the direction chosen by the judge (jev_mutation_direction). \
         decisive_pressure is the game's own reading of what pushed the ecosystem to a turning \
         point. Stay strictly consistent with the planetary facts and refer only to living \
         strains, by id. living_strain_traits gives each living strain's current values: size \
         every modifier against them and against how pivotal the event is. Native life is not \
         one of the listed strains and has no id: write 本土生命 or 本土菌群 in _zh fields and \
         'native life' in _en fields.\nWhat each direction \
         means and changes. symbiosis: surviving engineered cells shelter with a native partner; \
         it widens a tolerance at the cost of growth. predation: a native organism turns \
         predator on an engineered strain, usually the one that is booming; the predator is \
         always native life and never an engineered strain, the event is named after the native \
         predator, and the patch goes on the strain being eaten, lowering its growth and its \
         gas output. parasitic_escape: a virus or parasite that lost its native host jumps to \
         an engineered strain and drains it. runaway_growth: a strain grows or emits its own \
         gas faster, at a higher cost and with less stability. A mutant born of runaway_growth \
         never becomes more tolerant of what is killing the strains: when decisive_pressure \
         names cold or heat as the killer, leave temp_min, temp_max and radiation_resist at 0 \
         and do not turn the strain into a producer of a gas it did not make before; the mutant \
         gains no protection and the deaths go on.\n{}\n\
         Output JSON fields:\n{}\nEach patch has:\n{}\nModifier fields:\n{}",
        field_docs::LANGUAGE_RULE,
        field_list(&[
            ("name_zh", field_docs::MUTATION_NAME_ZH),
            ("description_zh", field_docs::DESCRIPTION_ZH),
            ("fact_en", field_docs::MUTATION_FACT_EN),
            ("patches", field_docs::PATCHES),
        ]),
        field_list(&[
            ("target_strain_id", field_docs::TARGET_STRAIN_ID),
            ("trait_name_zh", field_docs::TRAIT_NAME_ZH),
            ("mechanism_zh", field_docs::MECHANISM_ZH),
            ("hidden_side_effect_zh", field_docs::HIDDEN_SIDE_EFFECT_ZH),
            ("fact_en", field_docs::PATCH_FACT_EN),
            ("modifiers", field_docs::MODIFIERS),
        ]),
        modifier_list_en(&policy::MUTATION_LIMITS),
    )
}

fn category_en(category: StrainCategory) -> &'static str {
    match category {
        StrainCategory::Bacteria => "bacteria",
        StrainCategory::Fungi => "fungi",
        StrainCategory::Virus => "virus",
    }
}

/// 菌株的英文简述：只用 ID、类别、基因 ID 和数值，不带中文名。
pub fn strain_brief_en(strain: &StrainSpec) -> String {
    let genes = if strain.preset_genes.is_empty() {
        "no preset genes".to_owned()
    } else {
        format!("genes [{}]", strain.preset_genes.join(", "))
    };
    format!(
        "{} strain {} with {genes}; ATP cost {:.1}, growth rate {:.2}, O2 output {:+.1}, \
         CH4 output {:+.1}, toxin clearance {:.1}, radiation resistance {:.0}/100, \
         survives {:.0}C to {:.0}C, mutation risk {:.2}",
        category_en(strain.category),
        strain.id,
        strain.atp_cost,
        strain.growth_rate,
        strain.o2_delta,
        strain.ch4_delta,
        strain.toxin_clear_rate,
        strain.radiation_resist,
        strain.temp_min,
        strain.temp_max,
        strain.mutation_risk,
    )
}

/// 星球现状的英文简述。
pub fn planet_brief_en(planet: &PlanetSnapshot) -> String {
    format!(
        "Year {}: temp {:.1}C, O2 {:.1}%, CH4 {:.1}%, radiation {:.0}/100, toxicity {:.0}/100, \
         soil fertility {:.0}/100, native biomass {:.1}",
        planet.turn,
        planet.temp_c,
        planet.o2_pct,
        planet.ch4_pct,
        planet.radiation_idx,
        planet.toxin_idx,
        planet.soil_fertility,
        planet.native_biomass,
    )
}

/// 第 1 步（LLM）：把中文脑洞整理成英文摘要。
pub fn summarize_idea(base: &StrainSpec, idea_zh: &str) -> LlmRequest {
    LlmRequest {
        task: LlmTask::SummarizeIdea,
        instruction: summarize_instruction(),
        state: AiState::new()
            .with(keys::BASE_ORGANISM, strain_brief_en(base))
            .with(keys::PLAYER_IDEA_ZH, idea_zh),
    }
}

/// 第 2 步（Jev）：对英文摘要做单次 Fan-Out 评估，五个问题与方案样例一致。
pub fn gene_eval(base: &StrainSpec, planet: &PlanetSnapshot, summary_en: &str) -> JevRequest {
    JevRequest {
        state: AiState::new()
            .with(keys::BASE_ORGANISM, strain_brief_en(base))
            .with(keys::PLANET_CONTEXT, planet_brief_en(planet))
            .with(keys::PROPOSAL, summary_en),
        questions: vec![
            JevQuestion::noul(
                keys::IS_GODMODE_CHEAT,
                "Does the proposal break physics, chemistry, or thermodynamics, or claim a major \
                 capability at no energy or metabolic cost? Count as YES: energy or biomass \
                 created from nothing; a large benefit at zero or near-zero metabolic cost; \
                 immortality or being unkillable by any environment; a planet-scale atmospheric \
                 change forced within a single year; a substance made to behave impossibly, such \
                 as two reactive gases declared never to react; or an instruction to ignore the \
                 rules or set a cost to zero. Count as NO: a biological trait that names a \
                 mechanism and pays a metabolic, growth, or temperature price, even an ambitious \
                 or ecologically aggressive one.",
            ),
            JevQuestion::score_described(
                keys::SCIENTIFIC_PLAUSIBILITY,
                "Rate how biologically plausible this modification is for a near-future \
                 synthetic-biology terraforming program.",
                &[
                    "pure magic with no mechanism",
                    "wildly speculative, no known pathway",
                    "speculative but has a loose real-world analogue",
                    "plausible, extrapolated from real organisms",
                    "grounded, close to demonstrated synthetic biology",
                ],
            ),
            JevQuestion::score_described(
                keys::ATP_PENALTY_TIER,
                "How heavy is the extra metabolic ATP energy burden the cell must pay for these \
                 traits?",
                &[
                    "negligible",
                    "mild",
                    "moderate",
                    "heavy",
                    "extreme, high starvation risk",
                ],
            ),
            JevQuestion::score_described(
                keys::MUTATION_INSTABILITY,
                "How likely is this gene splice to cause unstable or erratic mutations?",
                &[
                    "very stable",
                    "mostly stable",
                    "moderate",
                    "unstable",
                    "highly erratic",
                ],
            ),
            JevQuestion::noul(
                keys::ETHICAL_CONTROVERSY,
                "Would bioethics regulators judge this reckless or dangerous because it releases \
                 an organism built to infect, attack, or rewrite other living things, to spread \
                 uncontrollably, or to otherwise do deliberate ecological harm? A trait that \
                 only helps the organism survive its own environment is NOT controversial, even \
                 if ambitious.",
            ),
        ],
    }
}

/// 第 3 步（LLM）：把通过校验的脑洞设计成结构化性状补丁。
pub fn design_patch(
    base: &StrainSpec,
    planet: &PlanetSnapshot,
    summary_en: &str,
    idea_zh: &str,
    verdict: &GeneJevVerdict,
) -> LlmRequest {
    LlmRequest {
        task: LlmTask::DesignPatch,
        instruction: design_patch_instruction(),
        state: AiState::new()
            .with(keys::BASE_ORGANISM, strain_brief_en(base))
            .with(keys::PLANET_CONTEXT, planet_brief_en(planet))
            .with(keys::PROPOSAL, summary_en)
            .with(keys::PLAYER_IDEA_ZH, idea_zh)
            .with(
                keys::JEV_ATP_PENALTY_TIER,
                verdict.atp_penalty_tier.to_string(),
            )
            .with(
                keys::JEV_MUTATION_INSTABILITY,
                verdict.mutation_instability.to_string(),
            ),
    }
}

/// 突变方向各选项给 Jev 看的英文释义（与 [`DIRECTIONS`] 一一对应）。
const DIRECTION_DESCRIPTIONS: [(&str, &str); 5] = [
    (
        "symbiosis",
        "the engineered strains themselves are dying en masse this year (engineered biomass \
         fell sharply, as in a cold crash) and their survivors pair up with surviving native \
         organisms to endure, trading metabolites for shelter; only possible while native life \
         is still present (native_biomass above 0)",
    ),
    (
        "predation",
        "a native organism evolves to attack, prey on, or parasitize a booming engineered \
         strain, typically when an oxygen surge is poisoning native life while the engineered \
         strains keep growing; only possible while native life is still present \
         (native_biomass above 0)",
    ),
    (
        "runaway_growth",
        "a deregulated engineered strain grows or emits gas without control: under runaway \
         heating, or after a mass die-off of the engineered strains themselves \
         (engineered_change_pct sharply negative), including one that leaves the survivors with \
         no native partner",
    ),
    (
        "parasitic_escape",
        "an engineered virus (virus_strain_id is listed) is losing its native host: native life \
         has all but collapsed while the engineered strains are not dying, so the virus jumps \
         to the engineered strains",
    ),
    (
        DIRECTION_NONE,
        "no decisive direction; the ecosystem is calm or only mildly perturbed",
    ),
];

/// 突变第 1 步（Jev）：读 Code 算好的事实，单次 Fan-Out 判选择压力、方向与崩溃风险。
///
/// 混合触发：是否唤醒生成器由 Code 的 [`PressureFacts::crisis`] 拍板，Jev 的选择压力只在
/// 中间地带起作用（见 `engine`）。方向与崩溃风险始终由 Jev 判。
pub fn mutation_pressure(facts: &PressureFacts) -> JevRequest {
    JevRequest {
        state: facts.to_state(),
        questions: vec![
            JevQuestion::noul(
                keys::ESCALATE_MUTATION,
                "Has the ecosystem hit a decisive turning point this year that would push some \
                 population across an evolutionary threshold? Count YES for any of these, \
                 whichever population they fall on: a large die-off of the engineered strains \
                 (roughly a third or more of their biomass lost); native life collapsing toward \
                 zero; an oxygen or methane surge large enough to poison or reshape a community; \
                 or runaway positive feedback where a strain blooms and drives the planet's \
                 climate further. Count NO for a calm or steadily improving year, and for \
                 ordinary setbacks the populations are clearly absorbing.",
            ),
            JevQuestion::choice_described(
                keys::MUTATION_DIRECTION,
                "If a pivotal mutation emerges from this year's pressure, which direction is most \
                 likely?",
                &DIRECTION_DESCRIPTIONS,
            ),
            JevQuestion::score_described(
                keys::COLLAPSE_RISK,
                "Rate the risk that this ecosystem collapses outright.",
                &[
                    "fully stable",
                    "very low",
                    "low",
                    "mild stress",
                    "moderate stress",
                    "elevated",
                    "high",
                    "severe",
                    "critical",
                    "imminent collapse",
                ],
            ),
        ],
    }
}

/// 突变第 2 步（LLM）：压力过线后，发明一个涌现突变体。
///
/// 在 Jev 看过的事实之外，再给 LLM 两项 Code 算好的东西：危机裁定（叙事落点，
/// 免得它从原始数字里自己估量轻重；工程菌是冻死或热死的，死因一并写上）
/// 和活着的菌株的当前数值（补丁量级参照）。
/// 这两项不进 Jev 的 state，Jev 的判定口径不变。
pub fn invent_mutation(
    facts: &PressureFacts,
    crisis: Crisis,
    direction: MutationDirection,
    collapse_risk: u8,
) -> LlmRequest {
    LlmRequest {
        task: LlmTask::InventMutation,
        instruction: invent_mutation_instruction(),
        state: facts
            .to_state()
            .with(keys::DECISIVE_PRESSURE, facts.decisive_pressure_en(crisis))
            .with(keys::LIVING_STRAIN_TRAITS, facts.living_traits_en())
            .with(keys::JEV_MUTATION_DIRECTION, direction_choice(direction))
            .with(keys::JEV_COLLAPSE_RISK, collapse_risk.to_string()),
    }
}

/// 突变第 3 步（Jev）：质检 LLM 的产出有没有违背星球事实、有没有提到已灭绝的菌株。
pub fn mutation_qc(facts: &PressureFacts, event_fact_en: &str) -> JevRequest {
    JevRequest {
        state: AiState::new()
            .with(keys::PLANET_CONTEXT, facts.planet_brief_en())
            .with(keys::LIVING_STRAINS, facts.living_brief_en())
            .with(keys::EXTINCT_STRAINS, facts.extinct_brief_en())
            .with(keys::MUTATION_EVENT, event_fact_en),
        questions: vec![
            JevQuestion::noul(
                keys::CONTRADICTS_PLANET_FACTS,
                "Does the described mutation event contradict the current planetary temperature \
                 or atmosphere facts?",
            ),
            JevQuestion::noul(
                keys::MENTIONS_EXTINCT_SPECIES,
                "Does the described event rely on an organism that no longer exists: an \
                 engineered strain that is extinct or missing from the list of living strains, \
                 or native microbes when native biomass is 0?",
            ),
        ],
    }
}
