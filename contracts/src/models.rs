//! 数据契约：全游戏唯一的“接口总线”数据结构。本文件只有定义，没有业务逻辑。
//!
//! 字段与策划方案里的 Pydantic 骨架逐一对应。与方案不同之处只有三点，
//! 都来自 Python → Rust 的语言差异或方案本身的留白：
//! 1. 方案里的字符串枚举（category / payload_tier / source_module）写成 enum；
//! 2. `PlanetDelta` 额外携带各菌株的生物量变化：方案的 Python 版靠共享引用回读
//!    `StrainSpec.biomass`，Rust 没有这种别名，需要一条显式的数据通路；
//! 3. 方案只给了类型名、没给字段的结构（`StrainPatch`、`FinanceReport` 以及阶段二 / 三
//!    的出入参），字段按方案的文字描述补齐。
//!
//! 文件末尾是阶段四（总装）的出入参：方案没有给这些类型，按它的五步时序和双屏内容清单定义。

use serde::{Deserialize, Serialize};

// ───────────────────────── MVP 规则常量 ─────────────────────────

/// 1 局 = 20 回合（1 回合 = 1 年）。
pub const MVP_TOTAL_TURNS: u32 = 20;

/// 20 回合内宜居指数达到该值即胜利。
pub const HABITABILITY_WIN_THRESHOLD: f64 = 80.0;

// ───────────────────────── 星球 ─────────────────────────

/// 星球当前状态快照（方案中的 `PlanetState`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanetSnapshot {
    /// 当前回合，从 1 开始。
    pub turn: u32,
    /// 地表均温 (°C)。
    pub temp_c: f64,
    /// 氧气占比 (%)。
    pub o2_pct: f64,
    /// 甲烷占比 (%)，强温室气体。
    pub ch4_pct: f64,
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

impl Default for PlanetSnapshot {
    /// 方案中 `PlanetState` 的默认值，即锈铁荒漠 (Rust-1) 的开局状态。
    fn default() -> Self {
        Self {
            turn: 1,
            temp_c: -45.0,
            o2_pct: 0.2,
            ch4_pct: 18.0,
            toxin_idx: 65.0,
            radiation_idx: 80.0,
            soil_fertility: 5.0,
            native_biomass: 12.0,
            habitability: 0.0,
        }
    }
}

/// 单回合客观变化量：字段含义同 [`PlanetSnapshot`]，数值为“本回合后 - 本回合前”。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanetDelta {
    /// 本变化量对应的回合（刚结算完的那一年）。
    pub turn: u32,
    pub temp_c: f64,
    pub o2_pct: f64,
    pub ch4_pct: f64,
    pub toxin_idx: f64,
    pub radiation_idx: f64,
    pub soil_fertility: f64,
    pub native_biomass: f64,
    pub habitability: f64,
    /// 各在轨菌株的生物量变化。
    pub strain_biomass: Vec<StrainBiomassDelta>,
}

/// 单个菌株在一个回合内的生物量变化。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrainBiomassDelta {
    pub strain_id: String,
    pub before: f64,
    pub after: f64,
}

// ───────────────────────── 微生物 ─────────────────────────

/// 微生物类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrainCategory {
    /// 大气化工厂 / 拓荒先锋。
    Bacteria,
    /// 土壤工程师 / 生态基建。
    Fungi,
    /// 基因黑客 / 远程热更新。
    Virus,
}

/// 标准微生物数据结构（方案中的 `StrainSpec`，字段一致）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrainSpec {
    pub id: String,
    pub name: String,
    pub category: StrainCategory,
    /// 已选基础基因 ID。
    pub preset_genes: Vec<String>,
    /// 玩家自由文本魔改描述。
    pub custom_mod_text: String,
    // 以下由 Code（基础值）+ Jev（评估惩罚）+ LLM（结构化补丁）共同定型
    /// 代谢能耗（过高会饿死）。
    pub atp_cost: f64,
    /// 增殖率。
    pub growth_rate: f64,
    /// 产氧系数。
    pub o2_delta: f64,
    /// 产 / 耗甲烷系数。
    pub ch4_delta: f64,
    /// 降毒系数。
    pub toxin_clear_rate: f64,
    /// 抗辐射阈值 (0-100)。
    pub radiation_resist: f64,
    /// 最低存活温度。
    pub temp_min: f64,
    /// 最高存活温度。
    pub temp_max: f64,
    /// 变异风险 (0-1)。
    pub mutation_risk: f64,
    /// 当前在星球的存量。
    pub biomass: f64,
}

/// 补丁的属性修正：对 [`StrainSpec`] 同名数值字段的加法增量。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct StrainModifiers {
    pub atp_cost: f64,
    pub growth_rate: f64,
    pub o2_delta: f64,
    pub ch4_delta: f64,
    pub toxin_clear_rate: f64,
    pub radiation_resist: f64,
    pub temp_min: f64,
    pub temp_max: f64,
    pub mutation_risk: f64,
}

/// 基因魔改补丁：性状名、机制简述、属性修正、1 个隐藏生态副作用。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrainPatch {
    pub target_strain_id: String,
    /// 性状的科学命名。
    pub trait_name_zh: String,
    /// 机制简述。
    pub mechanism_zh: String,
    /// 隐藏生态副作用。
    pub hidden_side_effect_zh: String,
    /// 给 AI 上下文用的英文事实。
    pub fact_en: String,
    /// 属性修正。
    pub modifiers: StrainModifiers,
}

/// 火箭载荷等级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayloadTier {
    /// 小型廉价探针：便宜但易损。
    Probe,
    /// 重型生态方舟：贵，自带营养基质。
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
    /// 记忆权重 (0-1)。
    pub memory_weight: f64,
}

// ───────────────────────── 地球 ─────────────────────────

/// 地球端状态快照（方案中的 `EarthState`，字段一致）。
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
    /// 方案中 `EarthState` 的默认值。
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
    /// 对赌违约扣款：回合结算时直接划走的部分。经质询谈下来的追回额记在质询结果里，不在这里。
    pub covenant_penalty_musd: f64,
    pub cash_after_musd: f64,
    pub public_hype_delta: f64,
    pub hype_expectation_delta: f64,
    pub gov_trust_delta: f64,
    pub vc_patience_delta: f64,
}

// ───────────────────────── 总账本 ─────────────────────────

/// 单一事实来源（方案中的 `WorldLedger`，字段一致）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldLedger {
    pub planet: PlanetSnapshot,
    pub strains: Vec<StrainSpec>,
    pub earth: EarthSnapshot,
    /// 经 Jev 筛选留存的核心历史记忆。
    pub pinned_memories: Vec<String>,
}

// ───────────────────────── 阶段二：bio_ai 出入参 ─────────────────────────

/// Jev 对玩家自由魔改的单次 Fan-Out 评估结果：原始分，未经 Code 加工。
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

/// 自定义基因合成的结局。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SynthesisOutcome {
    /// 通过 Jev 校验并完成合成。ATP 惩罚可能重到落地即饿死，但菌株是合规的。
    Synthesized,
    /// 被判定为“许愿式无敌词条”，驳回。
    RejectedAsCheat,
    /// 生物合理性被评为“纯魔法”，驳回。
    RejectedAsImplausible,
    /// 本次没有产出：Jev / LLM 不可用、输出无法解析，或者玩家的脑洞是空的。
    Unavailable,
}

/// 自定义基因合成结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrainSynthesisResult {
    pub outcome: SynthesisOutcome,
    /// Jev 原始评估；Jev 没能给出评估时为 `None`。
    pub verdict: Option<GeneJevVerdict>,
    /// 没有合成时的中文原因；驳回时是科学家的吐槽。
    pub rejection_reason_zh: Option<String>,
    /// LLM 生成、经 Code 钳制并计入 Jev 惩罚的性状补丁。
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

/// Jev 对回合末地球舆情 / 资本 / 团队的单次 Fan-Out 评估结果：原始分，未经 Code 加工。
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

/// 危机类型：由谁来质询。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrisisKind {
    /// ApexVC 对赌质询，质询方是 VC 合伙人。
    VcCovenantReview,
    /// 政府听证会，质询方是听证主席。
    GovHearing,
}

/// 危机听证会 / 质询的上下文：一轮交锋需要的全部信息都在这里，引擎自己不记状态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrisisContext {
    pub turn: u32,
    pub kind: CrisisKind,
    /// 当前第几轮（从 1 开始）。
    pub round: u8,
    /// 最多几轮（MVP：1~2）。
    pub max_rounds: u8,
    /// 本场的筹码（百万美元）：对赌质询是 VC 要追回的金额，听证会是被冻结待议的拨款。
    pub stake_musd: f64,
    /// 质询方本轮的发问：第 1 轮是开场白，之后是上一轮回复里的追问。
    pub opening_zh: String,
    /// 从账本切片出来、锁死的客观事实。
    pub facts_en: Vec<String>,
    pub earth: EarthSnapshot,
    pub pinned_memories: Vec<String>,
}

/// Jev 对一轮辩护的评估：原始分，未经 Code 加工。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HearingJevVerdict {
    /// Score 1-5：辩护说服力。
    pub persuasiveness: u8,
    /// Score 1-5：诚实度。
    pub honesty: u8,
}

/// 一轮听证 / 质询交锋的结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HearingRoundResult {
    /// Jev 原始评估；Jev 没能给出评估时为 `None`，这一轮不算数。
    pub verdict: Option<HearingJevVerdict>,
    /// 这一轮折算出的拨款 / 宽限系数 (0-1)。本场结束时按它结算，没结束时只是参考。
    pub funding_multiplier: f64,
    /// LLM 扮演的 VC 合伙人 / 听证主席回复。
    pub reply_zh: String,
    /// 下一轮的上下文（已带上这一轮的交锋）；本场结束时为 `None`。
    pub next_round: Option<CrisisContext>,
    /// 结算后的地球快照；本场没结束时与传入的一致。
    pub earth: EarthSnapshot,
    pub events: Vec<WorldEvent>,
}

/// 回合末地球端结算结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnEarthOutcome {
    /// 结算后的地球快照。
    pub earth: EarthSnapshot,
    pub finance: FinanceReport,
    /// Jev 原始评估；Jev 没能给出评估时为 `None`，这一年只结算固定收支。
    pub verdict: Option<EarthJevVerdict>,
    /// 2 条不同立场的新闻头条 + 1 条尖锐评论。
    pub headlines_zh: Vec<String>,
    /// 科学家内部反馈（未触发时为 `None`）。
    pub scientist_feedback_zh: Option<String>,
    /// 危机触发标识：非空则需暂停回合进入听证 / 质询。
    pub crisis: Option<CrisisContext>,
    pub events: Vec<WorldEvent>,
}

// ───────────────────────── 阶段四：总装（编排器）出入参 ─────────────────────────
//
// 方案对阶段四只给了 `TurnOrchestrator.execute_turn()` 的五步时序和双屏的内容清单，
// 没有给出入参。下面的类型按那份清单定义：客户端只靠它们画出左右两屏，不直接碰三个模块。

/// 一局游戏进行到哪一步（编排器这台状态机的状态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamePhase {
    /// 战前备战：组装、魔改、发射都在这一步；交出发言就结算这一年。
    Planning,
    /// 危机中断：这一年的结算停在质询 / 听证会上，等玩家的辩护。
    Crisis,
    /// 已经分出结局，只能读档或开新局。
    Over,
}

/// 结局。前两种失败是方案 MVP 规格里的败北条件，冰球团灭是 Gate 4 点名要能打出来的结局。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameEnding {
    /// 宜居胜利：20 回合内宜居指数达到胜利线。
    HabitableVictory,
    /// 资金断链破产：一年结算完，现金小于 0。
    Bankruptcy,
    /// 信任崩盘：公众热度或政府信任连续 3 回合崩盘，项目被叫停。
    TrustCollapse,
    /// 大氧化冰球团灭：星球冻成冰球，在轨工程菌全部灭绝。
    IceballWipeout,
    /// 20 回合打完，宜居指数没到胜利线。
    TimeUp,
}

/// 结局报告。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndingReport {
    pub ending: GameEnding,
    /// 分出结局的那一年。
    pub turn: u32,
    /// 给玩家看的结语：这一局是怎么走到这一步的。
    pub summary_zh: String,
}

/// 左屏状态球的颜色档（方案：锈红 → 紫褐 → 冰白 / 翠绿）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanetLook {
    /// 锈红：开局的锈铁荒漠，还没有成气候的工程菌。
    RustRed,
    /// 紫褐：工程菌已经铺开，星球在被改造。
    PurpleBrown,
    /// 冰白：冻成了冰球。
    IceWhite,
    /// 翠绿：宜居指数过了半程。
    Green,
}

/// 宜居指数五项里的一项：达标线、当前值、得分。左屏靠它标出“哪一项还没达标、差多少分”。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HabitabilityCheck {
    /// 项目名：温度、氧气、毒素、辐射、土壤。
    pub name_zh: String,
    /// 达标线的文字描述，如 `5~30°C`。
    pub target_zh: String,
    /// 当前值。
    pub value: f64,
    /// 是否在达标区间内。
    pub met: bool,
    /// 本项计入宜居指数的分数。
    pub score: f64,
    /// 本项的满分。
    pub weight: f64,
}

/// 基因工坊目录里的一个预设基因节点。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneInfo {
    pub id: String,
    pub name_zh: String,
    pub category: StrainCategory,
    /// 给玩家看的效果说明。
    pub effect_zh: String,
    /// 这个基因占用的 ATP 能耗。
    pub atp_cost: f64,
}

/// 基因工坊里的一份菌株设计（图纸）。可以反复发射。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrainDesign {
    /// 设计好的菌株。`id` 由编排器分配，发射后就是它在星球上的菌株 ID；`biomass` 恒为 0。
    pub strain: StrainSpec,
    /// ATP 能耗是否在预算内（`validate_strain_budget` 的第一个返回值）。超支也能发射，落地后会饿死。
    pub viable: bool,
    /// 能耗惩罚系数（`validate_strain_budget` 的第二个返回值）：0 为不超支。
    pub atp_overload: f64,
    /// 自由魔改得来的设计：改自哪一份设计。预设基因直接组装的为 `None`。
    pub base_design_id: Option<String>,
    /// 自由魔改得来的设计：合成出的性状补丁。
    pub custom_patch: Option<StrainPatch>,
    /// 已经发射过几发。
    pub launches: u32,
}

/// 一次自由文本魔改的记录（五步时序的第 ① 步，调用 `synthesize_custom_strain`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SynthesisRecord {
    pub turn: u32,
    /// 在哪一份设计上魔改。
    pub base_design_id: String,
    /// 玩家的脑洞原文。
    pub idea_zh: String,
    /// `bio_ai` 的原始结果。
    pub result: StrainSynthesisResult,
    /// 合成成功时，新图纸的设计 ID；被驳回或没有产出时为 `None`。
    pub new_design_id: Option<String>,
}

/// 一次发射的记录（五步时序的第 ① 步，扣发射费并调用 `deploy_strain`）。
///
/// 着陆结果（含探针是否坠毁）不在这里：它由 `eco_sim` 在当年的结算里公布。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaunchRecord {
    pub turn: u32,
    pub design_id: String,
    pub strain_name: String,
    pub payload_tier: PayloadTier,
    /// 这一发的发射费（百万美元）。
    pub fee_musd: f64,
    /// 付完发射费之后的现金。
    pub cash_after_musd: f64,
    /// 这一发被资方塞进了商业菌株（对赌质询的附加条件）时，那株菌的名字。
    pub commercial_rider_zh: Option<String>,
}

/// 质询 / 听证会的一轮交锋：质询方的发问、玩家的辩护、引擎的裁定。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HearingExchange {
    pub kind: CrisisKind,
    pub round: u8,
    /// 这一轮开始时，本场的筹码（百万美元）。
    pub stake_musd: f64,
    /// 质询方这一轮的发问。
    pub question_zh: String,
    /// 玩家的辩护原文。
    pub defense_zh: String,
    /// `earth_ai` 的原始结果。
    pub result: HearingRoundResult,
}

/// 一次 AI 调用的记录：哪一年、哪个模块的哪一步、谁答的、花了多久、用了多少 token 和钱。
///
/// 编排器每调完一次 AI 模块，就把模块这次发出的调用逐条记成这个。只用来统计延迟与成本、
/// 排查降级，不参与任何结算。硬编码装配不发 AI 请求，没有这种记录。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiCallRecord {
    pub turn: u32,
    pub module: SourceModule,
    /// 编排器的哪一步发出的：`customize_strain`、`evaluate_mutation`、`settle_turn`、
    /// `crisis_hearing`、`prune_memories`。
    pub step: String,
    /// 调的是什么：`jev`（一次 Fan-Out）或 LLM 任务名（如 `invent_mutation`）。
    pub task: String,
    /// 谁答的：`Jev`、`Claude`、`DeepSeek（兜底）`。
    pub provider: String,
    /// 服务方回包里报的模型名；请求没到服务方（网络失败）时为空串。
    pub model: String,
    /// 失败的原因；成功时为 `None`。失败的调用由模块自己降级，这里只是记下来。
    pub error_zh: Option<String>,
    pub latency_ms: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// 美元成本；不知道这家价目（Jev、DeepSeek）时为 `None`，只看 token。
    pub cost_usd: Option<f64>,
}

/// 一个回合的完整战报：五步时序各自的产出，按原样保存，回放时原样重放。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnReport {
    /// 这份战报对应的回合（年）。
    pub turn: u32,

    // ① 战前备战
    /// 这一年在基因工坊提交的自由魔改。
    pub syntheses: Vec<SynthesisRecord>,
    /// 这一年的发射。
    pub launches: Vec<LaunchRecord>,

    // ② 客观物理推演
    /// 这一年开头生效的补丁：上一年写进账本的突变。
    pub applied_patches: Vec<StrainPatch>,
    /// 这一年结算后的星球。
    pub planet: PlanetSnapshot,
    pub planet_delta: PlanetDelta,
    /// 这一年结算后宜居指数的五项明细。
    pub habitability_items: Vec<HabitabilityCheck>,
    /// 这一年结算后的在轨菌株（灭绝的留在表里，`biomass` 为 0）。
    pub strains: Vec<StrainSpec>,
    /// 这一年结算后状态球的颜色档。
    pub planet_look: PlanetLook,

    // ③ 外星生态涌现
    /// 这一年涌现的突变；它的补丁已写进账本，下一年生效。
    pub mutation: Option<MutationEvent>,

    // ④ 地球结算与舆论
    /// 玩家这一年的发布会发言；空串表示没开发布会。
    pub pr_statement_zh: String,
    /// `earth_ai` 的原始结算结果：账目、头条、科学家反馈、危机标识。
    pub earth_outcome: TurnEarthOutcome,

    // ⑤ 危机中断与记忆归档
    /// 这一年的质询 / 听证会交锋，按轮次排列。
    pub hearing: Vec<HearingExchange>,
    /// 这一年还停在质询上、等玩家的辩护。
    pub awaiting_defense: bool,
    /// 这一年做了记忆裁剪时，新留进核心记忆的条目；没轮到裁剪的年份为 `None`。
    pub memories_kept: Option<Vec<String>>,
    /// 这一年全部结算完（含质询）之后的地球账本；质询还没答完时是质询前的。
    pub earth: EarthSnapshot,
    /// 同一时刻的对赌条款，中文说明；没有对赌时为空串。
    pub covenant_zh: String,
    /// 同一时刻的承诺账本（含已到期结账的），中文说明。
    pub promises_zh: Vec<String>,
    /// 这一年写进事件账本的全部事件，按产生的先后排列。
    pub events: Vec<WorldEvent>,
    /// 这一年分出了结局。
    pub ending: Option<EndingReport>,
}

/// 左屏：外星观测站。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObservatoryView {
    /// 星球当前读数。
    pub planet: PlanetSnapshot,
    /// 状态球的颜色档。
    pub look: PlanetLook,
    /// 宜居指数的五项明细：温度、氧气、毒素、辐射、土壤。
    pub habitability_items: Vec<HabitabilityCheck>,
    /// 冰球线 (°C)：均温掉到它以下，星球冻成冰球。
    pub iceball_temp_c: f64,
    /// 在轨菌株（灭绝的留在表里，`biomass` 为 0）。
    pub strains: Vec<StrainSpec>,
    /// 已写进账本、下一年生效的突变补丁。
    pub pending_patches: Vec<StrainPatch>,
    /// 基因工坊：18 个预设基因。
    pub gene_catalog: Vec<GeneInfo>,
    /// 基因工坊：ATP 预算（能量槽的满格）。
    pub atp_budget: f64,
    /// 基因工坊：这一局设计过的图纸。
    pub designs: Vec<StrainDesign>,
    /// 发射场：探针 / 方舟的单价（百万美元）。
    pub probe_fee_musd: f64,
    pub ark_fee_musd: f64,
    /// 这一年已经发射、还在路上的火箭。
    pub launches_this_turn: Vec<LaunchRecord>,
    /// 资方要求下一发火箭带上的商业菌株；没有这项条件时为 `None`。
    pub commercial_rider_zh: Option<String>,
}

/// 右屏：地球指挥部。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeadquartersView {
    /// 核心账本栏：现金、固定开销、公众热度 vs 心理预期、政府信任、VC 耐心。
    pub earth: EarthSnapshot,
    /// 当前对赌条款的中文说明；没有对赌时为空串。
    pub covenant_zh: String,
    /// 公开承诺的账本（含已到期结账的），中文说明。
    pub promises_zh: Vec<String>,
    /// 核心记忆：裁剪后留下的长期记忆，加上还没轮到裁剪的近期大事。
    pub pinned_memories: Vec<String>,
    /// 危机弹窗：非空时回合停在质询 / 听证会上。
    pub crisis: Option<CrisisContext>,
    /// 崩盘线：公众热度 / 政府信任不高于它，这一回合算崩盘。
    pub collapse_level: f64,
    /// 连续崩盘满这么多个回合即败北（方案：3）。
    pub collapse_turns: u32,
    /// 公众热度已经连续崩盘几个回合。
    pub hype_collapse_streak: u32,
    /// 政府信任已经连续崩盘几个回合。
    pub gov_collapse_streak: u32,
}

/// 双屏视图：客户端每次操作之后拿它重画两屏。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameView {
    /// 这一局的随机种子。
    pub seed: u64,
    /// 正在进行的回合；一局结束后停在分出结局的那一年。
    pub turn: u32,
    pub phase: GamePhase,
    pub ending: Option<EndingReport>,
    /// 左屏：外星观测站。
    pub observatory: ObservatoryView,
    /// 右屏：地球指挥部。
    pub headquarters: HeadquartersView,
}

/// 编排器拒绝一条玩家指令的原因类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectionReason {
    /// 现在这一步做不了这件事：比如质询没答完就想结算下一年。
    WrongPhase,
    /// 没有这份设计。
    UnknownDesign,
    /// 基因组合不合法：不认识的基因、跨类别、重复、一个都没选。
    InvalidGenes,
    /// 现金不够付发射费。
    InsufficientCash,
    /// 该填的文本是空的：魔改脑洞、质询辩护。
    EmptyInput,
    /// 存档读不出来，或者和当前版本的仿真对不上。
    BadSave,
}

/// 编排器拒绝了一条玩家指令。被拒绝的指令不改变任何游戏状态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandRejection {
    pub reason: RejectionReason,
    /// 给玩家看的中文说明。
    pub message_zh: String,
}
