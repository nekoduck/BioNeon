//! 接口契约：三个引擎的 trait（方案中的 `IEcoSimEngine` / `IBioAIEngine` / `IEarthAIEngine`）。
//!
//! Rust 化约定：
//! - 方案里的 `Protocol` → trait，全部对象安全，可用 `Box<dyn …>` 热插拔不同实现；
//! - `Send + Sync`：发售版是带渲染主循环的原生客户端，AI 调用（200ms~4s）要能丢到后台线程；
//! - AI 引擎方法不返回 `Result`：网络 / 模型失败必须在实现内部降级为确定性兜底内容，
//!   主循环永远拿得到结果。

use crate::models::{
    CrisisContext, EarthSnapshot, HearingRoundResult, MutationEvent, PayloadTier, PlanetDelta,
    PlanetSnapshot, StrainPatch, StrainSpec, StrainSynthesisResult, TurnEarthOutcome, WorldEvent,
};

/// [阶段一 / 模块 1] 行星生态与物理仿真沙盒：纯确定性 Code，零 AI 调用、零资金限制。
pub trait IEcoSimEngine: Send + Sync {
    /// 用随机种子初始化星球，返回初始快照。
    fn init_planet(&mut self, seed: u64) -> PlanetSnapshot;

    /// 校验菌株 ATP 代谢负载，返回 `(是否可存活, 能耗惩罚系数)`。
    fn validate_strain_budget(&self, strain: &StrainSpec) -> (bool, f64);

    /// 按火箭载荷等级（探针 / 方舟）投放菌株至星球。
    fn deploy_strain(&mut self, strain: StrainSpec, payload_tier: PayloadTier);

    /// 推进 1 年确定性仿真，返回新快照、精确变化量与客观事实事件。
    ///
    /// `external_patches` 为空切片即“无补丁”（对应方案中的 `None`）。
    fn step_turn(
        &mut self,
        external_patches: &[StrainPatch],
    ) -> (PlanetSnapshot, PlanetDelta, Vec<WorldEvent>);

    /// 当前在轨菌株（含最新生物量）。
    ///
    /// 方案的 Python 版靠共享可变引用回读 `StrainSpec.biomass`；Rust 没有这种别名，
    /// 所以补一个只读访问器。
    fn strains(&self) -> &[StrainSpec];
}

/// [阶段二 / 模块 2] AI 基因工坊与生态涌现引擎：Jev 裁判防作弊 + LLM 创世合成。
pub trait IBioAIEngine: Send + Sync {
    /// 英文摘要 → Jev 并发判合理性 / 作弊 / ATP 惩罚 / 变异率
    /// → 通过则调 LLM 生成结构化 `StrainPatch` → Code 数值钳制。
    fn synthesize_custom_strain(
        &self,
        base_strain: &StrainSpec,
        player_idea_zh: &str,
        planet_ctx: &PlanetSnapshot,
    ) -> StrainSynthesisResult;

    /// Jev 判选择压力 → 低于阈值直接返回 `None`
    /// → 高于阈值调 LLM 发明涌现突变体 → Jev 物理事实一致性质检。
    fn evaluate_and_spawn_mutation(
        &self,
        planet_ctx: &PlanetSnapshot,
        delta: &PlanetDelta,
        active_strains: &[StrainSpec],
    ) -> Option<MutationEvent>;
}

/// [阶段三 / 模块 3] 地球资本、舆论与博弈剧场：Code 账本 + Jev 单次 Fan-Out 路由 + LLM 剧场。
pub trait IEarthAIEngine: Send + Sync {
    /// 单次 Jev Fan-Out（公众兴奋 / 画饼指数 / 媒体暴雷 / VC 警报 / 科学家反应）
    /// → Code 按公式结算现金流、热度、预期阈值、信任值
    /// → 按需调 LLM 生成头条 + 科学家反馈 + 危机触发标识。
    fn settle_turn_pr_and_finance(
        &self,
        earth: &EarthSnapshot,
        planet_delta: &PlanetDelta,
        pr_statement_zh: &str,
        pinned_memories: &[String],
    ) -> TurnEarthOutcome;

    /// 听证会 / VC 对赌质询交锋（1~2 轮）：Jev 评估辩护说服力与诚实度
    /// → 折算真实拨款 / 宽限系数 → LLM 扮演 VC 合伙人或听证主席回复。
    fn run_crisis_hearing_round(
        &self,
        crisis_ctx: &CrisisContext,
        player_defense_zh: &str,
    ) -> HearingRoundResult;

    /// 用 Jev Noul 筛选对未来融资 / 秋后算账有长期价值的核心事件。
    fn prune_long_term_memories(&self, recent_events: &[WorldEvent]) -> Vec<String>;
}

/// 编译期保证三个接口都能作为 trait object 使用。
#[allow(dead_code)]
fn assert_object_safe(_: &dyn IEcoSimEngine, _: &dyn IBioAIEngine, _: &dyn IEarthAIEngine) {}
