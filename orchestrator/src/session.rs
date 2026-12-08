//! 一局游戏的全部状态。除了生态引擎内部的大气和菌群（那是 `eco_sim` 自己的），
//! 一局里所有要记住的东西都在这里，整体可序列化：存档存的就是它。

use contracts::{
    AiCallRecord, CrisisContext, EndingReport, GamePhase, LaunchRecord, PayloadTier,
    PlanetSnapshot, SourceModule, StrainDesign, StrainPatch, StrainSpec, SynthesisRecord,
    TurnReport, WorldEvent, WorldLedger,
};
use earth_ai::ledger;
use serde::{Deserialize, Serialize};

use crate::rules;

/// 交给生态引擎的一条指令。按发生顺序记下来：读档时照着重放一遍，就得到同一颗星球。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EcoCommand {
    /// `deploy_strain`。
    Deploy {
        strain: StrainSpec,
        payload_tier: PayloadTier,
    },
    /// `step_turn`，带着当年生效的补丁。
    Step { patches: Vec<StrainPatch> },
}

/// 一局游戏的状态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub seed: u64,
    /// 正在进行的回合；一局结束后停在分出结局的那一年。
    pub turn: u32,
    pub phase: GamePhase,
    pub ending: Option<EndingReport>,

    /// 单一事实来源：星球、在轨菌株、地球账本、裁剪后留下的长期记忆。
    pub ledger: WorldLedger,
    /// 只追加的事件账本：四个来源（三个模块 + 编排器）的全部事件。
    pub event_ledger: Vec<WorldEvent>,
    /// 事件账本里，这个下标之后的事件还没轮到记忆裁剪。
    pub unpruned_from: usize,
    /// 事件账本里，这个下标之后的事件属于正在进行的这一年。
    pub turn_events_from: usize,

    /// 基因工坊里的图纸。
    pub designs: Vec<StrainDesign>,
    /// 下一份图纸的编号。
    pub next_design_number: u32,
    /// 已写进账本、下一年生效的突变补丁。
    pub pending_patches: Vec<StrainPatch>,
    /// 资方“塞入商业菌株”的条件还没兑现：下一发火箭要捎上它。
    pub commercial_rider_due: bool,

    /// 这一年等着玩家辩护的质询。
    pub crisis: Option<CrisisContext>,
    pub hype_collapse_streak: u32,
    pub gov_collapse_streak: u32,

    /// 这一年备战阶段的记录；结算时并入当年的战报。
    pub syntheses_this_turn: Vec<SynthesisRecord>,
    pub launches_this_turn: Vec<LaunchRecord>,
    /// 逐回合战报。最后一份可能还停在质询上。
    pub reports: Vec<TurnReport>,

    /// 交给生态引擎的指令流水，读档时重放。
    pub eco_log: Vec<EcoCommand>,

    /// 真实装配下这一局的全部 AI 调用（硬编码装配不记）。
    #[serde(default)]
    pub ai_calls: Vec<AiCallRecord>,
}

impl Session {
    /// 开局状态。`planet` 是生态引擎 `init_planet` 给的开局快照。
    pub fn new(seed: u64, planet: PlanetSnapshot) -> Self {
        Self {
            seed,
            turn: 1,
            phase: GamePhase::Planning,
            ending: None,
            ledger: WorldLedger {
                planet,
                strains: Vec::new(),
                earth: contracts::EarthSnapshot::default(),
                pinned_memories: Vec::new(),
            },
            event_ledger: Vec::new(),
            unpruned_from: 0,
            turn_events_from: 0,
            designs: Vec::new(),
            next_design_number: 1,
            pending_patches: Vec::new(),
            commercial_rider_due: false,
            crisis: None,
            hype_collapse_streak: 0,
            gov_collapse_streak: 0,
            syntheses_this_turn: Vec::new(),
            launches_this_turn: Vec::new(),
            reports: Vec::new(),
            eco_log: Vec::new(),
            ai_calls: Vec::new(),
        }
    }

    /// 还没轮到记忆裁剪的近期事件。
    pub fn unpruned(&self) -> &[WorldEvent] {
        &self.event_ledger[self.unpruned_from.min(self.event_ledger.len())..]
    }

    /// 核心记忆：裁剪后留下的长期记忆，加上近期的大事（包括这一年的）。
    pub fn pinned_memories(&self) -> Vec<String> {
        self.memories_before(u32::MAX)
    }

    /// 结算时传给 `earth_ai` 的核心记忆：只到上一年为止。这一年的事另经 `turn_events` 传。
    pub fn memories_before(&self, turn: u32) -> Vec<String> {
        self.ledger
            .pinned_memories
            .iter()
            .cloned()
            .chain(
                self.unpruned()
                    .iter()
                    .filter(|event| {
                        event.turn < turn && event.memory_weight >= rules::RECENT_MEMORY_WEIGHT
                    })
                    .map(ledger::memory_line),
            )
            .collect()
    }

    /// 正在进行的这一年到目前为止的全部事件。
    pub fn this_turn_events(&self) -> &[WorldEvent] {
        &self.event_ledger[self.turn_events_from.min(self.event_ledger.len())..]
    }

    /// 在轨工程菌的总量。
    pub fn engineered_biomass(&self) -> f64 {
        self.ledger
            .strains
            .iter()
            .map(|strain| strain.biomass)
            .sum()
    }

    /// 按 ID 找图纸。
    pub fn design(&self, design_id: &str) -> Option<&StrainDesign> {
        self.designs
            .iter()
            .find(|design| design.strain.id == design_id)
    }

    /// 分配下一个图纸 ID。
    pub fn next_design_id(&mut self) -> String {
        let id = format!("strain-{}", self.next_design_number);
        self.next_design_number += 1;
        id
    }

    /// 编排器自己记一条事件。
    pub fn orchestrator_event(
        &self,
        memory_weight: f64,
        fact_en: String,
        display_zh: String,
    ) -> WorldEvent {
        WorldEvent {
            turn: self.turn,
            source_module: SourceModule::Orchestrator,
            fact_en,
            display_zh,
            memory_weight,
        }
    }
}
