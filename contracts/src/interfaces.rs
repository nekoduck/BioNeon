//! 接口契约：三个引擎的 trait，方法与《MVP 落地方案》的 `Protocol` 一一对应；
//! 外加阶段四的编排器接口 [`ITurnOrchestrator`]，是客户端驱动一局游戏的唯一入口。
//!
//! Rust 化约定：
//! - `Protocol` → 对象安全的 trait，可用 `Box<dyn …>` 热插拔不同实现；
//! - `Send + Sync`：发售版是带渲染主循环的原生客户端，AI 调用要能放到后台线程；
//! - AI 引擎方法不返回 `Result`：网络 / 模型失败必须在实现内部降级为确定性兜底内容；
//! - 编排器的指令方法返回 `Result<_, CommandRejection>`：被拒绝的只会是玩家的指令
//!   （阶段不对、钱不够、设计不存在），不是 AI 故障，被拒绝的指令不改变任何状态。

use crate::models::{
    AiCallRecord, CommandRejection, CrisisContext, EarthSnapshot, GameView, HearingRoundResult,
    LaunchRecord, MutationEvent, PayloadTier, PlanetDelta, PlanetSnapshot, StrainCategory,
    StrainDesign, StrainPatch, StrainSpec, StrainSynthesisResult, SynthesisRecord,
    TurnEarthOutcome, TurnReport, WorldEvent,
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
    fn step_turn(
        &mut self,
        external_patches: Option<Vec<StrainPatch>>,
    ) -> (PlanetSnapshot, PlanetDelta, Vec<WorldEvent>);

    /// 星球上的工程菌现在的样子：投放时的规格加上已经生效的补丁，`biomass` 是现在的存量。
    /// 灭绝的也在（菌量为 0），坠毁的探针不在。
    ///
    /// 这个方法是阶段四人工评审后加的，方案原文没有：编排器和双屏靠它知道在轨菌株的性状，
    /// 不必照补丁的取值规则自己另记一份。
    fn active_strains(&self) -> Vec<StrainSpec>;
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
    ///
    /// `turn_events` 是这一年到目前为止的事件（阶段一的着陆、死因、里程碑等）：菌株为什么死，
    /// 照阶段一写下的死因读，不在这里另算一遍。这个参数是阶段四人工评审后加的，方案原文没有。
    fn evaluate_and_spawn_mutation(
        &self,
        planet_ctx: &PlanetSnapshot,
        delta: &PlanetDelta,
        active_strains: &[StrainSpec],
        turn_events: &[WorldEvent],
    ) -> Option<MutationEvent>;
}

/// [阶段三 / 模块 3] 地球资本、舆论与博弈剧场：Code 账本 + Jev 单次 Fan-Out 路由 + LLM 剧场。
pub trait IEarthAIEngine: Send + Sync {
    /// 单次 Jev Fan-Out（公众兴奋 / 画饼指数 / 媒体暴雷 / VC 警报 / 科学家反应）
    /// → Code 按公式结算现金流、热度、预期阈值、信任值
    /// → 按需调 LLM 生成头条 + 科学家反馈 + 危机触发标识。
    ///
    /// `planet` 是这一年结算后的行星快照（与 `planet_delta` 同一年）：头条写得出绝对读数，
    /// 到期的承诺由 Code 拿它核对兑没兑现。这个参数是阶段三人工评审后加的，方案原文没有。
    ///
    /// `turn_events` 是这一年在星球和发射场上发生的事（冻成冰球、解冻、越过胜利线、突变、
    /// 商业菌株搭车……），`pinned_memories` 只管往年留下来的核心记忆。这个参数是阶段四人工评审
    /// 后加的，方案原文没有。
    fn settle_turn_pr_and_finance(
        &self,
        earth: &EarthSnapshot,
        planet: &PlanetSnapshot,
        planet_delta: &PlanetDelta,
        pr_statement_zh: &str,
        turn_events: &[WorldEvent],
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

/// [阶段四 / 模块 4] 主循环编排器：中央状态机 + 事件账本，按严格时序把三个引擎串起来。
///
/// 方案只点了 `TurnOrchestrator.execute_turn()` 这一个方法名和它的五步时序；其余方法对应方案里
/// “后端 API、随时存档 / 读档、完整战报回放”和双屏上的各个操作区，是阶段四接口设计时定的。
///
/// 五步时序落在这些方法上：
/// - ① 战前备战：[`design_strain`](Self::design_strain)、[`customize_strain`](Self::customize_strain)、
///   [`launch`](Self::launch)。只在备战阶段可用，立即生效：魔改当场出结果，发射当场扣费并投放；
/// - ②③④：[`execute_turn`](Self::execute_turn) 交出发言，依次推演星球、评估突变、结算地球；
/// - ⑤ 危机中断与记忆归档：触发质询时 `execute_turn` 停在危机上，
///   [`answer_crisis`](Self::answer_crisis) 逐轮作答；答完（或没有危机）才收尾这一年：
///   每 3 回合裁剪一次记忆、判定结局、进入下一年。
///
/// 客户端只经这个接口驱动游戏，只靠它返回的数据画两屏。
pub trait ITurnOrchestrator: Send + Sync {
    /// 开一局新游戏，返回开局的双屏视图。同一个种子、同样的操作，星球一侧逐位一致。
    fn new_game(&mut self, seed: u64) -> GameView;

    /// 当前的双屏视图：左屏外星观测站、右屏地球指挥部。
    fn view(&self) -> GameView;

    /// 完整战报：从第 1 回合到现在，每个回合一份。存档里有它，读档后可以原样回放。
    fn battle_report(&self) -> Vec<TurnReport>;

    /// [基因工坊] 勾选预设基因组装一份菌株设计，校验 ATP 预算。不花钱。
    ///
    /// `name_zh` 留空时由编排器按底盘和基因起名。
    fn design_strain(
        &mut self,
        category: StrainCategory,
        gene_ids: &[String],
        name_zh: &str,
    ) -> Result<StrainDesign, CommandRejection>;

    /// [基因工坊] 在一份设计上提交自由文本魔改：调 `bio_ai.synthesize_custom_strain()`。
    ///
    /// 合成成功时得到一份新的设计（新的菌株 ID），原设计不变；被驳回或没有产出时只留下记录。
    fn customize_strain(
        &mut self,
        design_id: &str,
        idea_zh: &str,
    ) -> Result<SynthesisRecord, CommandRejection>;

    /// [发射场] 把一份设计装上火箭：扣发射费，调 `eco_sim.deploy_strain()`。
    ///
    /// 着陆结果在这一年的战报里公布。现金不够付发射费时拒绝。
    fn launch(
        &mut self,
        design_id: &str,
        payload_tier: PayloadTier,
    ) -> Result<LaunchRecord, CommandRejection>;

    /// 结束本回合：交出发布会发言（空串 = 不开发布会），结算这一年。
    ///
    /// 依次调 `eco_sim.step_turn()`（带上一年写进账本的突变补丁）、
    /// `bio_ai.evaluate_and_spawn_mutation()`、`earth_ai.settle_turn_pr_and_finance()`。
    /// 触发质询 / 听证会时停在危机上（战报的 `awaiting_defense` 为真），否则当场收尾这一年。
    fn execute_turn(&mut self, pr_statement_zh: &str) -> Result<TurnReport, CommandRejection>;

    /// 危机中断时回应质询方：调 `earth_ai.run_crisis_hearing_round()` 打一轮。
    ///
    /// 返回这一年更新后的战报；本场质询结束时一并收尾这一年。
    fn answer_crisis(&mut self, defense_zh: &str) -> Result<TurnReport, CommandRejection>;

    /// 存档：把整局状态写成一段文本，任何时候都可以存（包括质询中途）。
    fn save(&self) -> String;

    /// 读档：用存档文本恢复整局状态，返回恢复后的双屏视图。读不出来时拒绝，当前这一局不受影响。
    fn load(&mut self, save: &str) -> Result<GameView, CommandRejection>;

    /// 这一局到现在的全部 AI 调用，按调用的先后排列（存档里有它，读档后接着记）。
    /// 用来统计每回合的延迟与成本；硬编码装配不发 AI 请求，返回空表。
    ///
    /// 这个方法是阶段四人工评审后加的：没有它，客户端量不出一回合等了多久、一局花了多少钱。
    fn ai_calls(&self) -> Vec<AiCallRecord>;
}

/// 编译期保证四个接口都能作为 trait object 使用。
#[allow(dead_code)]
fn assert_object_safe(
    _: &dyn IEcoSimEngine,
    _: &dyn IBioAIEngine,
    _: &dyn IEarthAIEngine,
    _: &dyn ITurnOrchestrator,
) {
}
