//! 数据契约：全游戏唯一的“接口总线”数据结构。
//!
//! 字段与《MVP 落地方案》的 Pydantic 骨架一一对应。Rust 化调整只有三处：
//! 1. `StrainSpec` 中“由 Code + Jev + LLM 共同定型”的那组数值收拢为 [`StrainTraits`]，
//!    基因节点增量、魔改补丁增量、菌株最终值共用同一组字段；
//! 2. 方案里的字符串枚举（category / payload_tier / source_module 等）改为强类型 enum；
//! 3. 为闭合阶段一物理循环补了三个字段：`PlanetSnapshot::co2_pct`（方案温室公式的
//!    `k2 * CO2` 项需要）、`StrainTraits::soil_build_rate` / `native_suppress_rate`
//!    （真菌造土、病毒压制本土生态的生态位需要）。

use serde::{Deserialize, Serialize};

// ───────────────────────── MVP 规则常量 ─────────────────────────

/// 1 局 = 20 回合（1 回合 = 1 年，“超代谢合成生物学”世界观）。
pub const MVP_TOTAL_TURNS: u32 = 20;

/// 20 回合内宜居指数达到该值即胜利。
pub const HABITABILITY_WIN_THRESHOLD: f64 = 80.0;

// ───────────────────────── 星球 ─────────────────────────

/// 星球当前状态快照（方案中的 `PlanetState`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanetSnapshot {
    /// 当前回合，从 1 开始；每次 `step_turn` 后 +1。
    pub turn: u32,
    /// 地表均温 (°C)。
    pub temp_c: f64,
    /// 氧气占比 (%)。
    pub o2_pct: f64,
    /// 甲烷占比 (%)，强温室气体。
    pub ch4_pct: f64,
    /// 二氧化碳占比 (%)，弱温室气体（甲烷被氧化后的产物）。
    pub co2_pct: f64,
    /// 地表毒物 / 酸度 (0-100)。
    pub toxin_idx: f64,
    /// 辐射强度 (0-100)。
    pub radiation_idx: f64,
    /// 土壤肥力 (0-100)。
    pub soil_fertility: f64,
    /// 本土微生物生物量。
    pub native_biomass: f64,
    /// 综合宜居度 (0-100)。
    pub habitability: f64,
}

/// 单回合客观变化量：字段含义同 [`PlanetSnapshot`]，数值为“本回合后 − 本回合前”。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanetDelta {
    /// 本变化量对应的回合（刚结算完的那一年）。
    pub turn: u32,
    pub temp_c: f64,
    pub o2_pct: f64,
    pub ch4_pct: f64,
    pub co2_pct: f64,
    pub toxin_idx: f64,
    pub radiation_idx: f64,
    pub soil_fertility: f64,
    pub native_biomass: f64,
    pub habitability: f64,
    /// 各在轨菌株的生物量变化。
    pub strains: Vec<StrainBiomassDelta>,
}

/// 单个菌株在一个回合内的生物量变化。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrainBiomassDelta {
    pub strain_id: String,
    pub before: f64,
    pub after: f64,
}

// ───────────────────────── 微生物 ─────────────────────────

/// 微生物类别：三者承担不同生态位，不是数值换皮。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrainCategory {
    /// 大气化工厂 / 拓荒先锋。
    Bacteria,
    /// 土壤工程师 / 生态基建。
    Fungi,
    /// 基因黑客 / 远程热更新（依赖宿主）。
    Virus,
}

/// 菌株的数值性状。
///
/// 三种用法共用这一组字段：
/// - 菌株最终值（[`StrainSpec::traits`]，绝对值）；
/// - 基因节点的贡献（加法增量）；
/// - 魔改 / 突变补丁（[`StrainPatch::modifiers`]，加法增量）。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct StrainTraits {
    /// 代谢能耗（ATP）。超出预算会饿死。
    pub atp_cost: f64,
    /// 增殖率（每回合）。
    pub growth_rate: f64,
    /// 产氧系数：菌群铺满星球时每回合贡献的 O2 百分点。
    pub o2_delta: f64,
    /// 产 (+) / 耗 (−) 甲烷系数，口径同上。
    pub ch4_delta: f64,
    /// 降毒系数：菌群铺满星球时每回合降低的毒素指数。
    pub toxin_clear_rate: f64,
    /// 抗辐射阈值 (0-100)。
    pub radiation_resist: f64,
    /// 最低存活温度 (°C)。
    pub temp_min: f64,
    /// 最高存活温度 (°C)。
    pub temp_max: f64,
    /// 变异风险 (0-1)。
    pub mutation_risk: f64,
    /// 造土系数：菌群铺满星球时每回合提升的土壤肥力。
    pub soil_build_rate: f64,
    /// 压制本土生物系数：菌群铺满星球时每回合削减的本土生物量。
    pub native_suppress_rate: f64,
}

impl StrainTraits {
    /// 全零增量，供基因表 / 补丁用 `..StrainTraits::ZERO` 书写。
    pub const ZERO: Self = Self {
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

    /// 逐字段相加（基础值 + 基因增量 + 补丁增量）。
    pub fn plus(&self, delta: &Self) -> Self {
        Self {
            atp_cost: self.atp_cost + delta.atp_cost,
            growth_rate: self.growth_rate + delta.growth_rate,
            o2_delta: self.o2_delta + delta.o2_delta,
            ch4_delta: self.ch4_delta + delta.ch4_delta,
            toxin_clear_rate: self.toxin_clear_rate + delta.toxin_clear_rate,
            radiation_resist: self.radiation_resist + delta.radiation_resist,
            temp_min: self.temp_min + delta.temp_min,
            temp_max: self.temp_max + delta.temp_max,
            mutation_risk: self.mutation_risk + delta.mutation_risk,
            soil_build_rate: self.soil_build_rate + delta.soil_build_rate,
            native_suppress_rate: self.native_suppress_rate + delta.native_suppress_rate,
        }
    }

    /// 值域钳制（等价于方案里 Pydantic 的字段约束）：任何来源的数值落盘前都过这一关。
    pub fn clamped(&self) -> Self {
        let temp_min = bound(self.temp_min, -150.0, 150.0);
        Self {
            atp_cost: bound(self.atp_cost, 0.0, 40.0),
            growth_rate: bound(self.growth_rate, 0.0, 3.0),
            o2_delta: bound(self.o2_delta, -20.0, 20.0),
            ch4_delta: bound(self.ch4_delta, -20.0, 20.0),
            toxin_clear_rate: bound(self.toxin_clear_rate, -30.0, 30.0),
            radiation_resist: bound(self.radiation_resist, 0.0, 100.0),
            temp_min,
            temp_max: bound(self.temp_max, temp_min, 150.0),
            mutation_risk: bound(self.mutation_risk, 0.0, 1.0),
            soil_build_rate: bound(self.soil_build_rate, -30.0, 30.0),
            native_suppress_rate: bound(self.native_suppress_rate, -30.0, 30.0),
        }
    }
}

/// 不会 panic 的区间钳制；NaN 归到下界。
fn bound(value: f64, lo: f64, hi: f64) -> f64 {
    if value.is_nan() {
        lo
    } else {
        value.max(lo).min(hi)
    }
}

/// 标准微生物数据结构。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrainSpec {
    pub id: String,
    pub name: String,
    pub category: StrainCategory,
    /// 已选基础基因节点 ID。
    pub preset_genes: Vec<String>,
    /// 玩家自由文本魔改描述（阶段二使用）。
    pub custom_mod_text: String,
    /// 由 Code（基础值）+ Jev（评估惩罚）+ LLM（结构化补丁）共同定型的数值。
    pub traits: StrainTraits,
    /// 当前在星球上的存量。
    pub biomass: f64,
}

/// 基因魔改 / 突变补丁：对目标菌株性状的加法修正，由 Code 钳制后生效。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrainPatch {
    pub target_strain_id: String,
    /// 性状的科幻命名。
    pub name_zh: String,
    /// 机制简述。
    pub mechanism_zh: String,
    /// 隐藏生态副作用。
    pub hidden_side_effect_zh: String,
    /// 给 AI 上下文用的英文事实。
    pub fact_en: String,
    /// 性状修正（加法增量）。
    pub modifiers: StrainTraits,
}

/// 火箭载荷等级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayloadTier {
    /// 小型廉价探测器：载荷小、降落精度差。
    Probe,
    /// 重型生态方舟：昂贵，自带营养基质，落地存活率高。
    Ark,
}

// ───────────────────────── 事件账本 ─────────────────────────

/// 事件来源模块。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceModule {
    EcoSim,
    BioAi,
    EarthAi,
    Orchestrator,
}

/// 只追加事件账本的统一事实记录单元。
///
/// 所有 AI 的上下文只能从账本切片，模块间严禁私传散装字符串。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldEvent {
    pub turn: u32,
    pub source_module: SourceModule,
    /// 精简英文事实（喂给 Jev / LLM）。
    pub fact_en: String,
    /// 中文展示文案（给玩家看）。
    pub display_zh: String,
    /// 记忆权重 (0-1)，供长期记忆裁剪使用。
    pub memory_weight: f64,
}

// ───────────────────────── 地球 ─────────────────────────

/// 地球端状态快照（方案中的 `EarthState`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EarthSnapshot {
    /// 现金（百万美元）。
    pub cash_musd: f64,
    /// 每回合固定开销。
    pub burn_rate_musd: f64,
    /// 公众热度 / 支持率 (0-100)。
    pub public_hype: f64,
    /// 公众 / 资本心理预期阈值（画饼会拉高它）。
    pub hype_expectation: f64,
    /// 政府信任度 (0-100)。
    pub gov_trust: f64,
    /// VC 耐心值 (0-100)。
    pub vc_patience: f64,
    /// 当前 VC 对赌条款描述。
    pub active_covenant: String,
    /// 历史画过的饼。
    pub promised_milestones: Vec<String>,
}

impl Default for EarthSnapshot {
    /// MVP 开局值（方案中 `EarthState` 的默认值）。
    fn default() -> Self {
        Self {
            cash_musd: 500.0,
            burn_rate_musd: 40.0,
            public_hype: 40.0,
            hype_expectation: 30.0,
            gov_trust: 60.0,
            vc_patience: 70.0,
            active_covenant: String::new(),
            promised_milestones: Vec::new(),
        }
    }
}

/// 单回合资金流水与情绪变化。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FinanceReport {
    pub turn: u32,
    pub cash_before_musd: f64,
    /// 固定开销。
    pub burn_musd: f64,
    /// 广告 / 发布会支出。
    pub pr_spend_musd: f64,
    /// 政府科研局拨款。
    pub gov_grant_musd: f64,
    /// ApexVC 注资。
    pub vc_funding_musd: f64,
    /// 公众众筹。
    pub public_funding_musd: f64,
    /// 对赌违约扣款。
    pub covenant_penalty_musd: f64,
    pub cash_after_musd: f64,
    pub public_hype_delta: f64,
    pub hype_expectation_delta: f64,
    pub gov_trust_delta: f64,
    pub vc_patience_delta: f64,
}

// ───────────────────────── 总账本 ─────────────────────────

/// 单一事实来源：星球 + 菌株 + 地球 + 事件账本 + 核心记忆。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldLedger {
    pub planet: PlanetSnapshot,
    pub strains: Vec<StrainSpec>,
    pub earth: EarthSnapshot,
    /// 只追加的事件账本。
    pub events: Vec<WorldEvent>,
    /// 经 Jev 筛选留存的核心历史记忆。
    pub pinned_memories: Vec<String>,
}

// ───────────────────────── 阶段二：bio_ai 出入参 ─────────────────────────

/// Jev 对玩家自由魔改的单次 Fan-Out 评估结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneJevVerdict {
    /// Noul：是否为“许愿式无敌词条”（概率）。
    pub is_godmode_cheat: f64,
    /// Score 1-5：生物合理性。
    pub scientific_plausibility: u8,
    /// Score 1-5：额外 ATP 代谢惩罚档位。
    pub atp_penalty_tier: u8,
    /// Score 1-5：基因不稳定 / 变异率。
    pub mutation_instability: u8,
    /// Noul：是否触发伦理争议（概率）。
    pub ethical_controversy: f64,
}

/// 自定义基因合成结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrainSynthesisResult {
    /// 是否通过 Jev 合法性校验并完成合成。
    pub accepted: bool,
    pub verdict: GeneJevVerdict,
    /// 被拦截时的中文原因（科学家吐槽）。
    pub rejection_reason_zh: Option<String>,
    /// LLM 生成并经 Code 钳制的性状补丁。
    pub patch: Option<StrainPatch>,
    /// 打完补丁的合规菌株。
    pub strain: Option<StrainSpec>,
    pub events: Vec<WorldEvent>,
}

/// 突变方向（Jev Choice）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MutationDirection {
    /// 共生。
    Symbiosis,
    /// 掠食。
    Predation,
    /// 失控繁殖。
    RunawayGrowth,
    /// 寄生逃逸。
    ParasiticEscape,
}

/// 涌现突变 / 生态事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MutationEvent {
    pub turn: u32,
    pub direction: MutationDirection,
    /// Jev Noul：选择压力概率（超过阈值才唤醒 LLM）。
    pub selection_pressure: f64,
    /// Jev Score 1-10：生态崩溃风险。
    pub collapse_risk: u8,
    pub name_zh: String,
    pub description_zh: String,
    pub fact_en: String,
    /// 回写仿真的参数补丁，下回合经 `step_turn(external_patches)` 生效。
    pub patches: Vec<StrainPatch>,
}

// ───────────────────────── 阶段三：earth_ai 出入参 ─────────────────────────

/// 主流舆论定调（Jev Choice）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaAngle {
    /// 奇迹。
    Miracle,
    /// 平庸。
    Mediocre,
    /// 生态殖民争议。
    EcoColonialism,
    /// 骗局。
    Scam,
}

/// MVP 的两名核心科学家。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scientist {
    /// 保守院士 Dr. Chen。
    DrChen,
    /// 激进合成生物学家 Dr. Vance。
    DrVance,
}

/// Jev 对回合末地球舆情 / 资本 / 团队的单次 Fan-Out 评估结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EarthJevVerdict {
    /// Score 1-10：公众兴奋度。
    pub public_excitement: u8,
    /// Score 1-10：夸大 / 画饼指数。
    pub hype_gap: u8,
    /// Noul：媒体是否嗅到造假（概率）。
    pub media_scandal: f64,
    /// Noul：VC 是否触发撤资 / 对赌警报（概率）。
    pub vc_alarm: f64,
    /// Noul：政府是否批准拨款（概率）。
    pub gov_grant_approved: f64,
    pub media_angle: MediaAngle,
    /// Choice：哪位科学家产生强烈反应。
    pub reacting_scientist: Option<Scientist>,
    /// Noul：是否爆发团队矛盾 / 辞职风险（概率）。
    pub team_conflict: f64,
}

/// 危机类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrisisKind {
    /// VC 对赌质询。
    VcCovenantReview,
    /// 政府听证会。
    GovHearing,
    /// 媒体暴雷。
    MediaScandal,
}

/// 危机听证会 / 质询的上下文。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrisisContext {
    pub turn: u32,
    pub kind: CrisisKind,
    /// 当前第几轮（从 1 开始）。
    pub round: u8,
    /// 最多几轮（MVP：1~2）。
    pub max_rounds: u8,
    /// 质询方开场白。
    pub opening_zh: String,
    /// 从账本切片出来、锁死的客观事实。
    pub facts_en: Vec<String>,
    pub earth: EarthSnapshot,
    pub pinned_memories: Vec<String>,
}

/// 一轮听证 / 质询交锋的结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HearingRoundResult {
    /// Jev Score 1-5：辩护说服力。
    pub persuasiveness: u8,
    /// Jev Score 1-5：诚实度。
    pub honesty: u8,
    /// 折算后的拨款 / 宽限系数。
    pub funding_multiplier: f64,
    /// LLM 扮演的 VC 合伙人 / 听证主席回复。
    pub reply_zh: String,
    /// 本场危机是否结束。
    pub concluded: bool,
    /// 结算后的地球快照。
    pub earth: EarthSnapshot,
    pub events: Vec<WorldEvent>,
}

/// 回合末地球端结算结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnEarthOutcome {
    /// 结算后的地球快照。
    pub earth: EarthSnapshot,
    pub finance: FinanceReport,
    pub verdict: EarthJevVerdict,
    /// 2 条不同立场的新闻头条 + 1 条尖锐评论。
    pub headlines_zh: Vec<String>,
    /// 科学家内部反馈（未触发时为 `None`）。
    pub scientist_feedback_zh: Option<String>,
    /// 危机触发标识：非空则需暂停回合进入听证 / 质询。
    pub crisis: Option<CrisisContext>,
    pub events: Vec<WorldEvent>,
}
