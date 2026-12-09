//! 一局战役：星球侧的回合状态机与单一事实账本。
//!
//! 每一年的流转（方案总装时序的第 1~3 步）：
//! - **备战**（[`Phase::Planning`]）：玩家登记菌株设计、请基因工坊合成自定义性状、发射火箭；
//! - **推演**（[`Campaign::advance_year`]）：把排队的补丁交给 `step_turn`，读回快照、变化量和事件；
//! - **涌现**（[`Phase::AwaitingEvolution`]）：把真实变化量交给 bio_ai 判定突变，
//!   突变补丁排进队列，下一年结算时生效（[`Campaign::apply_ai_result`]）。
//!
//! 战役层保存一份在轨菌株的镜像（[`Colony`]）：仿真引擎只经 trait 访问，看不到它内部的菌株表，
//! 而 bio_ai 判突变需要在轨菌株的当前数值。镜像的补丁规则与 eco_sim 结算补丁时一致，
//! 菌量每年从 `PlanetDelta::strain_biomass` 读回。

use contracts::{
    HABITABILITY_WIN_THRESHOLD, IEcoSimEngine, MVP_TOTAL_TURNS, MutationEvent, PayloadTier,
    PlanetDelta, PlanetSnapshot, SourceModule, StrainModifiers, StrainPatch, StrainSpec,
    StrainSynthesisResult, SynthesisOutcome, WorldEvent,
};

use crate::jobs::{AiResult, AiTask, SynthesisTarget};

/// 设计编号的前缀：S01、S02……
const DESIGN_PREFIX: &str = "S";
/// 战役层自己写进账本的事件的记忆权重。
const ENDING_WEIGHT: f64 = 1.0;
const MUTATION_WEIGHT: f64 = 0.8;
const PUSH_WEIGHT: f64 = 0.4;

/// eco_sim 点名一株菌的事实句式：`<开头>'<名字>' (<编号>)<接续>……`，每项是 `(开头, 接续)`。
/// 照抄 eco_sim engine.rs 的原文（连 "A ark" 也照抄）。名字是玩家起的，或者带着 LLM 起的性状名，
/// 补丁说明是 LLM 写的，都可能夹带 "(S01)"、"crashed" 这样的字样，所以认事件时锚定整段句式，
/// 不在整句里找子串。
const STRAIN_FACTS: [(&str, &str); 8] = [
    PROBE_CRASH_FACT,
    ("A probe resupplied strain ", ": biomass "),
    ("An ark resupplied strain ", ": biomass "),
    ("A probe delivered strain ", " with biomass "),
    ("An ark delivered strain ", " with biomass "),
    ("Strain ", " acquired a new trait: "),
    ("Strain ", " went extinct: "),
    ("Strain ", " declined from "),
];
/// 探针坠毁：接续一直写到句尾。
const PROBE_CRASH_FACT: (&str, &str) = (
    "A probe carrying strain ",
    " crashed on landing; nothing was delivered.",
);

// ───────────────────────── 设计、在轨菌株、发射 ─────────────────────────

/// 一份菌株设计是怎么来的。
#[derive(Debug, Clone, PartialEq)]
pub enum DesignOrigin {
    /// 底盘 + 预设基因。
    Preset,
    /// 以另一份设计或在轨菌株为底，由基因工坊合成了自定义性状。
    Synthesized {
        base_id: String,
        patch: Box<StrainPatch>,
    },
}

/// 玩家登记的一份菌株设计（发射用的蓝图，菌量恒为 0）。
#[derive(Debug, Clone, PartialEq)]
pub struct Design {
    pub spec: StrainSpec,
    pub origin: DesignOrigin,
    /// 在第几年登记的。
    pub created_turn: u32,
}

impl Design {
    pub fn id(&self) -> &str {
        &self.spec.id
    }
}

/// 一株在轨菌株：仿真引擎里那株菌的镜像。灭绝的保留在表里，菌量为 0。
#[derive(Debug, Clone, PartialEq)]
pub struct Colony {
    /// 当前数值（含落地后打上的补丁）与当前菌量。
    pub spec: StrainSpec,
    /// 第一次在结算里出现的年份。
    pub landed_turn: u32,
    /// 每年结算后的菌量：`(年份, 菌量)`。
    pub biomass_history: Vec<(u32, f64)>,
    /// 落地后打上的补丁（突变、远程推送），按生效顺序。
    pub patches: Vec<StrainPatch>,
    /// 最近一次结算的净增殖（结算后 − 结算前，不含当年送达的菌量）。
    pub last_change: f64,
    /// 最近一条点名它的仿真事件，用来解释它为什么在涨或在跌。
    pub last_report_zh: Option<String>,
}

impl Colony {
    pub fn id(&self) -> &str {
        &self.spec.id
    }

    pub fn alive(&self) -> bool {
        self.spec.biomass > 0.0
    }
}

/// 一发火箭的着陆情况。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LandingOutcome {
    /// 已发射，结果要等这一年结算时公布。
    InTransit,
    Landed,
    Crashed,
}

/// 一发火箭。
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchRecord {
    /// 发射的年份。
    pub turn: u32,
    pub design_id: String,
    pub tier: PayloadTier,
    pub outcome: LandingOutcome,
}

/// 补丁的来源。
#[derive(Debug, Clone, PartialEq)]
pub enum PatchSource {
    /// 异星突变（bio_ai 发明）。
    Mutation { name_zh: String },
    /// 基因工坊合成后，远程推送给在轨菌株。
    RemotePush,
}

/// 排队等下一年结算时生效的补丁。
#[derive(Debug, Clone, PartialEq)]
pub struct QueuedPatch {
    pub patch: StrainPatch,
    pub source: PatchSource,
}

// ───────────────────────── 结局与阶段 ─────────────────────────

/// 一局的结局。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ending {
    /// 宜居指数越过胜利线。
    Terraformed { turn: u32, habitability: f64 },
    /// 期满仍未达标。
    Deadline {
        habitability: f64,
        best_habitability: f64,
    },
}

/// 回合状态机的阶段。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    /// 本年备战：可以设计、合成、发射，然后推进一年。
    Planning,
    /// 本年已结算，等待异星演化判定。
    AwaitingEvolution,
    /// 本局结束。
    Ended(Ending),
}

// ───────────────────────── 年度战报 ─────────────────────────

/// 一个设计在这一年的着陆结果。
#[derive(Debug, Clone, PartialEq)]
pub struct LandingNews {
    pub design_id: String,
    pub tier: PayloadTier,
    pub landed: u32,
    pub crashed: u32,
}

/// 一年结算的全部结果：星球前后、变化量、事件，以及战役层从中整理出的要点。
#[derive(Debug, Clone, PartialEq)]
pub struct YearReport {
    /// 结算的是第几年。
    pub turn: u32,
    pub before: PlanetSnapshot,
    pub after: PlanetSnapshot,
    pub delta: PlanetDelta,
    /// 仿真引擎报出的事件。
    pub events: Vec<WorldEvent>,
    pub landings: Vec<LandingNews>,
    /// 这一年第一次出现在星球上的菌株。
    pub new_colonies: Vec<String>,
    /// 这一年灭绝的菌株。
    pub extinctions: Vec<String>,
    /// 这一年生效的补丁。
    pub applied: Vec<QueuedPatch>,
    /// 这一年末的演化判定是否已经回来。
    pub evolution_resolved: bool,
    /// 这一年末涌现的突变（下一年生效）。
    pub mutation: Option<MutationEvent>,
}

// ───────────────────────── 基因工坊记录 ─────────────────────────

/// 合成结果被怎么用掉了。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SynthesisUse {
    /// 存成了一份新设计。
    NewDesign(String),
    /// 远程推送给了在轨菌株。
    RemotePush(String),
}

/// 基因工坊的一次合成。
#[derive(Debug, Clone, PartialEq)]
pub struct SynthesisRecord {
    pub ticket: u64,
    /// 在第几年提交的。
    pub turn: u32,
    pub target: SynthesisTarget,
    pub base: StrainSpec,
    pub idea_zh: String,
    pub result: StrainSynthesisResult,
    pub used: Option<SynthesisUse>,
}

impl SynthesisRecord {
    pub fn synthesized(&self) -> bool {
        self.result.outcome == SynthesisOutcome::Synthesized
    }
}

/// 一局的统计，结局画面用。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CampaignStats {
    pub probes: u32,
    pub arks: u32,
    pub crashes: u32,
    pub designs: u32,
    pub syntheses: u32,
    pub synthesized: u32,
    pub rejected: u32,
    pub mutations: u32,
    pub extinctions: u32,
    pub best_habitability: f64,
    pub best_turn: u32,
}

// ───────────────────────── 战役 ─────────────────────────

/// 一局战役。
pub struct Campaign {
    eco: Box<dyn IEcoSimEngine>,
    seed: u64,
    planet: PlanetSnapshot,
    /// 第 0 条是开局，第 N 条是第 N 年结算后。
    history: Vec<PlanetSnapshot>,
    designs: Vec<Design>,
    colonies: Vec<Colony>,
    launches: Vec<LaunchRecord>,
    queued: Vec<QueuedPatch>,
    /// 只追加的事件账本。
    ledger: Vec<WorldEvent>,
    reports: Vec<YearReport>,
    mutations: Vec<MutationEvent>,
    syntheses: Vec<SynthesisRecord>,
    phase: Phase,
    next_design: u32,
    next_ticket: u64,
}

impl Campaign {
    /// 用给定的仿真引擎和种子开一局。
    pub fn new(mut eco: Box<dyn IEcoSimEngine>, seed: u64) -> Self {
        let planet = eco.init_planet(seed);
        Self {
            eco,
            seed,
            history: vec![planet.clone()],
            planet,
            designs: Vec::new(),
            colonies: Vec::new(),
            launches: Vec::new(),
            queued: Vec::new(),
            ledger: Vec::new(),
            reports: Vec::new(),
            mutations: Vec::new(),
            syntheses: Vec::new(),
            phase: Phase::Planning,
            next_design: 1,
            next_ticket: 1,
        }
    }

    // ── 读 ──

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn planet(&self) -> &PlanetSnapshot {
        &self.planet
    }

    /// 正在备战的年份（从 1 开始）；结算完第 20 年后是 21。
    pub fn turn(&self) -> u32 {
        self.planet.turn
    }

    pub fn total_turns(&self) -> u32 {
        MVP_TOTAL_TURNS
    }

    pub fn history(&self) -> &[PlanetSnapshot] {
        &self.history
    }

    pub fn designs(&self) -> &[Design] {
        &self.designs
    }

    pub fn design(&self, id: &str) -> Option<&Design> {
        self.designs.iter().find(|design| design.id() == id)
    }

    pub fn colonies(&self) -> &[Colony] {
        &self.colonies
    }

    pub fn colony(&self, id: &str) -> Option<&Colony> {
        self.colonies.iter().find(|colony| colony.id() == id)
    }

    pub fn launches(&self) -> &[LaunchRecord] {
        &self.launches
    }

    /// 已发射、还没结算的火箭。
    pub fn in_transit(&self) -> impl Iterator<Item = &LaunchRecord> {
        self.launches
            .iter()
            .filter(|launch| launch.outcome == LandingOutcome::InTransit)
    }

    pub fn queued_patches(&self) -> &[QueuedPatch] {
        &self.queued
    }

    pub fn ledger(&self) -> &[WorldEvent] {
        &self.ledger
    }

    pub fn reports(&self) -> &[YearReport] {
        &self.reports
    }

    pub fn mutations(&self) -> &[MutationEvent] {
        &self.mutations
    }

    pub fn syntheses(&self) -> &[SynthesisRecord] {
        &self.syntheses
    }

    pub fn synthesis(&self, ticket: u64) -> Option<&SynthesisRecord> {
        self.syntheses.iter().find(|record| record.ticket == ticket)
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn is_over(&self) -> bool {
        matches!(self.phase, Phase::Ended(_))
    }

    /// 校验菌株 ATP 代谢负载：`(是否可存活, 能耗惩罚系数)`。
    pub fn validate_strain_budget(&self, strain: &StrainSpec) -> (bool, f64) {
        self.eco.validate_strain_budget(strain)
    }

    pub fn stats(&self) -> CampaignStats {
        let mut stats = CampaignStats {
            designs: self.designs.len() as u32,
            syntheses: self.syntheses.len() as u32,
            mutations: self.mutations.len() as u32,
            ..CampaignStats::default()
        };
        for launch in &self.launches {
            match launch.tier {
                PayloadTier::Probe => stats.probes += 1,
                PayloadTier::Ark => stats.arks += 1,
            }
            if launch.outcome == LandingOutcome::Crashed {
                stats.crashes += 1;
            }
        }
        for record in &self.syntheses {
            match record.result.outcome {
                SynthesisOutcome::Synthesized => stats.synthesized += 1,
                SynthesisOutcome::RejectedAsCheat | SynthesisOutcome::RejectedAsImplausible => {
                    stats.rejected += 1;
                }
                SynthesisOutcome::Unavailable => {}
            }
        }
        stats.extinctions = self
            .reports
            .iter()
            .map(|report| report.extinctions.len() as u32)
            .sum();
        for (turn, planet) in self.history.iter().enumerate() {
            if planet.habitability > stats.best_habitability {
                stats.best_habitability = planet.habitability;
                stats.best_turn = turn as u32;
            }
        }
        stats
    }

    // ── 备战 ──

    /// 登记一份新设计，返回分配的编号（S01、S02……）。菌量一律清零。
    pub fn add_design(&mut self, mut spec: StrainSpec, origin: DesignOrigin) -> String {
        let id = format!("{DESIGN_PREFIX}{:02}", self.next_design);
        self.next_design += 1;
        spec.id = id.clone();
        spec.biomass = 0.0;
        self.designs.push(Design {
            spec,
            origin,
            created_turn: self.turn(),
        });
        id
    }

    /// 发射 `count` 发火箭投放同一份设计。着陆结果在这一年结算时公布。
    pub fn launch(&mut self, design_id: &str, tier: PayloadTier, count: u32) -> Result<(), String> {
        if self.phase != Phase::Planning {
            return Err("现在不是备战阶段，不能发射".to_owned());
        }
        let spec = self
            .design(design_id)
            .ok_or_else(|| format!("没有编号为 {design_id} 的设计"))?
            .spec
            .clone();
        let turn = self.turn();
        for _ in 0..count {
            self.eco.deploy_strain(spec.clone(), tier);
            self.launches.push(LaunchRecord {
                turn,
                design_id: design_id.to_owned(),
                tier,
                outcome: LandingOutcome::InTransit,
            });
        }
        Ok(())
    }

    /// 为一次自由魔改准备 AI 任务。在轨菌株必须还活着。
    pub fn synthesis_task(
        &mut self,
        target: SynthesisTarget,
        idea_zh: &str,
    ) -> Result<AiTask, String> {
        if self.is_over() {
            return Err("本局已经结束".to_owned());
        }
        let base = match &target {
            SynthesisTarget::Design(id) => self
                .design(id)
                .ok_or_else(|| format!("没有编号为 {id} 的设计"))?
                .spec
                .clone(),
            SynthesisTarget::Colony(id) => {
                let colony = self.colony(id).ok_or_else(|| format!("星球上没有 {id}"))?;
                if !colony.alive() {
                    return Err(format!("{} 已经灭绝", colony.spec.name));
                }
                colony.spec.clone()
            }
        };
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        Ok(AiTask::Synthesis {
            ticket,
            target,
            base,
            idea_zh: idea_zh.trim().to_owned(),
            planet: self.planet.clone(),
        })
    }

    /// 把合成结果存成一份新设计，返回新编号。
    pub fn adopt_synthesis(&mut self, ticket: u64) -> Result<String, String> {
        let record = self.unused_synthesis(ticket)?;
        let (Some(strain), Some(patch)) =
            (record.result.strain.clone(), record.result.patch.clone())
        else {
            return Err("这次合成没有产出菌株".to_owned());
        };
        let base_id = record.base.id.clone();
        let patch = Box::new(patch);
        let id = self.add_design(strain, DesignOrigin::Synthesized { base_id, patch });
        if let Some(record) = self.syntheses.iter_mut().find(|r| r.ticket == ticket) {
            record.used = Some(SynthesisUse::NewDesign(id.clone()));
        }
        Ok(id)
    }

    /// 远程推送：把合成出的性状补丁排进下一年的结算，打在作为底的在轨菌株上。
    pub fn push_synthesis(&mut self, ticket: u64) -> Result<(), String> {
        let record = self.unused_synthesis(ticket)?;
        let SynthesisTarget::Colony(colony_id) = record.target.clone() else {
            return Err("只有以在轨菌株为底的合成结果才能远程推送".to_owned());
        };
        let Some(patch) = record.result.patch.clone() else {
            return Err("这次合成没有产出性状补丁".to_owned());
        };
        let colony = self
            .colony(&colony_id)
            .ok_or_else(|| format!("星球上没有 {colony_id}"))?;
        if !colony.alive() {
            return Err(format!("{} 已经灭绝，补丁无处落地", colony.spec.name));
        }
        let colony_name = colony.spec.name.clone();
        let turn = self.turn();
        self.ledger.push(event(
            turn,
            SourceModule::Orchestrator,
            PUSH_WEIGHT,
            format!(
                "Gene patch '{}' was relayed to strain {colony_id} in orbit; it takes effect at the next settlement.",
                patch.trait_name_zh
            ),
            format!(
                "基因补丁「{}」已远程推送给 {colony_name}，下一年结算时生效",
                patch.trait_name_zh
            ),
        ));
        self.queued.push(QueuedPatch {
            patch,
            source: PatchSource::RemotePush,
        });
        if let Some(record) = self.syntheses.iter_mut().find(|r| r.ticket == ticket) {
            record.used = Some(SynthesisUse::RemotePush(colony_id));
        }
        Ok(())
    }

    fn unused_synthesis(&self, ticket: u64) -> Result<&SynthesisRecord, String> {
        if self.is_over() {
            return Err("本局已经结束".to_owned());
        }
        let record = self
            .synthesis(ticket)
            .ok_or_else(|| format!("没有第 {ticket} 号合成记录"))?;
        if !record.synthesized() {
            return Err("这次魔改没有合成出性状".to_owned());
        }
        if record.used.is_some() {
            return Err("这份合成结果已经用掉了".to_owned());
        }
        Ok(record)
    }

    // ── 推演 ──

    /// 推进一年：结算排队的补丁和这一年的投放，读回快照、变化量和事件。
    ///
    /// 本局没有结束时进入 [`Phase::AwaitingEvolution`]，返回这一年的演化判定任务；
    /// 跑完后把结果交给 [`Campaign::apply_ai_result`]。
    pub fn advance_year(&mut self) -> Result<Option<AiTask>, String> {
        if self.phase != Phase::Planning {
            return Err("现在不能推进：上一年的演化判定还没回来，或本局已经结束".to_owned());
        }
        let before = self.planet.clone();

        // 1. 排队的补丁：镜像按 eco_sim 的同一规则先改，再交给引擎。
        let queued = std::mem::take(&mut self.queued);
        let mut applied = Vec::new();
        for item in &queued {
            if let Some(colony) = self
                .colonies
                .iter_mut()
                .find(|colony| colony.spec.id == item.patch.target_strain_id)
            {
                apply_modifiers(&mut colony.spec, &item.patch.modifiers);
                colony.patches.push(item.patch.clone());
                applied.push(item.clone());
            }
        }
        let patches: Vec<StrainPatch> = queued.into_iter().map(|item| item.patch).collect();

        // 2. 客观物理推演。
        let (after, delta, events) = self.eco.step_turn((!patches.is_empty()).then_some(patches));
        let year = delta.turn;

        // 3. 这一年的着陆结果：坠毁只出现在事件里。
        let landings = self.settle_landings(year, &events);

        // 4. 在轨菌株镜像：读回菌量，登记新落地的菌株，记下灭绝。
        let mut new_colonies = Vec::new();
        let mut extinctions = Vec::new();
        for change in &delta.strain_biomass {
            match self
                .colonies
                .iter_mut()
                .find(|colony| colony.spec.id == change.strain_id)
            {
                Some(colony) => {
                    colony.spec.biomass = change.after;
                    colony.last_change = change.after - change.before;
                    colony.biomass_history.push((year, change.after));
                }
                None => {
                    let Some(design) = self.design(&change.strain_id) else {
                        continue;
                    };
                    let mut spec = design.spec.clone();
                    spec.biomass = change.after;
                    self.colonies.push(Colony {
                        spec,
                        landed_turn: year,
                        biomass_history: vec![(year, change.after)],
                        patches: Vec::new(),
                        last_change: change.after - change.before,
                        last_report_zh: None,
                    });
                    new_colonies.push(change.strain_id.clone());
                }
            }
            if change.before > 0.0 && change.after <= 0.0 {
                extinctions.push(change.strain_id.clone());
            }
        }
        for colony in &mut self.colonies {
            if let Some(line) = events
                .iter()
                .rev()
                .find(|line| names_strain(line, &colony.spec))
            {
                colony.last_report_zh = Some(line.display_zh.clone());
            } else if delta
                .strain_biomass
                .iter()
                .any(|change| change.strain_id == colony.spec.id)
            {
                colony.last_report_zh = None;
            }
        }

        self.ledger.extend(events.iter().cloned());
        self.planet = after.clone();
        self.history.push(after.clone());

        // 5. 结局判定：越过胜利线立即胜利；结算完最后一年仍未达标即期满。
        let ending = if after.habitability >= HABITABILITY_WIN_THRESHOLD {
            Some(Ending::Terraformed {
                turn: year,
                habitability: after.habitability,
            })
        } else if year >= MVP_TOTAL_TURNS {
            Some(Ending::Deadline {
                habitability: after.habitability,
                best_habitability: self
                    .history
                    .iter()
                    .map(|planet| planet.habitability)
                    .fold(0.0, f64::max),
            })
        } else {
            None
        };

        let finished = ending.is_some();
        self.reports.push(YearReport {
            turn: year,
            before,
            after: after.clone(),
            delta: delta.clone(),
            events: events.clone(),
            landings,
            new_colonies,
            extinctions,
            applied,
            evolution_resolved: finished,
            mutation: None,
        });

        if let Some(ending) = ending {
            self.ledger.push(ending_event(year, ending));
            self.phase = Phase::Ended(ending);
            return Ok(None);
        }

        self.phase = Phase::AwaitingEvolution;
        Ok(Some(AiTask::Evolution {
            turn: year,
            planet: after,
            delta,
            strains: self
                .colonies
                .iter()
                .map(|colony| colony.spec.clone())
                .collect(),
            events,
        }))
    }

    /// 把这一年发出的火箭标成着陆或坠毁，按设计汇总。
    fn settle_landings(&mut self, year: u32, events: &[WorldEvent]) -> Vec<LandingNews> {
        let mut news: Vec<LandingNews> = Vec::new();
        for launch in self
            .launches
            .iter_mut()
            .filter(|launch| launch.turn == year && launch.outcome == LandingOutcome::InTransit)
        {
            let crashed_so_far = news
                .iter()
                .filter(|item| item.design_id == launch.design_id)
                .map(|item| item.crashed)
                .sum::<u32>() as usize;
            let crash_reports = events
                .iter()
                .filter(|line| reports_probe_crash(line, &launch.design_id))
                .count();
            launch.outcome = if launch.tier == PayloadTier::Probe && crashed_so_far < crash_reports
            {
                LandingOutcome::Crashed
            } else {
                LandingOutcome::Landed
            };
            let entry = match news
                .iter_mut()
                .position(|item| item.design_id == launch.design_id && item.tier == launch.tier)
            {
                Some(index) => &mut news[index],
                None => {
                    news.push(LandingNews {
                        design_id: launch.design_id.clone(),
                        tier: launch.tier,
                        landed: 0,
                        crashed: 0,
                    });
                    let last = news.len() - 1;
                    &mut news[last]
                }
            };
            match launch.outcome {
                LandingOutcome::Crashed => entry.crashed += 1,
                _ => entry.landed += 1,
            }
        }
        news
    }

    // ── 落账 AI 结果 ──

    /// 把一次 AI 调用的结果落账。
    pub fn apply_ai_result(&mut self, result: AiResult) -> Result<(), String> {
        match result {
            AiResult::Evolution { turn, mutation } => self.resolve_evolution(turn, mutation),
            AiResult::Synthesis {
                ticket,
                turn,
                target,
                base,
                idea_zh,
                result,
            } => {
                // 合成在后台跑，玩家等结果时照样能一路推进到结局；结局之后回来的结果
                // 不能再往账本、合成记录和结局统计里添东西。
                if self.is_over() {
                    return Err("本局已经结束，这次合成作废".to_owned());
                }
                self.ledger.extend(result.events.iter().cloned());
                self.syntheses.push(SynthesisRecord {
                    ticket,
                    turn,
                    target,
                    base: *base,
                    idea_zh,
                    result: *result,
                    used: None,
                });
                Ok(())
            }
        }
    }

    fn resolve_evolution(
        &mut self,
        turn: u32,
        mutation: Option<MutationEvent>,
    ) -> Result<(), String> {
        if self.phase != Phase::AwaitingEvolution {
            return Err("现在没有在等演化判定".to_owned());
        }
        if let Some(mutation) = mutation {
            for patch in &mutation.patches {
                self.queued.push(QueuedPatch {
                    patch: patch.clone(),
                    source: PatchSource::Mutation {
                        name_zh: mutation.name_zh.clone(),
                    },
                });
            }
            self.ledger.push(event(
                turn,
                SourceModule::BioAi,
                MUTATION_WEIGHT,
                mutation.fact_en.clone(),
                format!(
                    "异星突变「{}」：{}",
                    mutation.name_zh, mutation.description_zh
                ),
            ));
            if let Some(report) = self.reports.last_mut() {
                report.mutation = Some(mutation.clone());
            }
            self.mutations.push(mutation);
        }
        if let Some(report) = self.reports.last_mut() {
            report.evolution_resolved = true;
        }
        self.phase = Phase::Planning;
        Ok(())
    }
}

/// 把补丁的属性修正加到菌株上。与 eco_sim 在结算时打补丁的规则一致。
pub fn apply_modifiers(spec: &mut StrainSpec, modifiers: &StrainModifiers) {
    spec.atp_cost = (spec.atp_cost + modifiers.atp_cost).max(0.0);
    spec.growth_rate = (spec.growth_rate + modifiers.growth_rate).max(0.0);
    spec.o2_delta += modifiers.o2_delta;
    spec.ch4_delta += modifiers.ch4_delta;
    spec.toxin_clear_rate = (spec.toxin_clear_rate + modifiers.toxin_clear_rate).max(0.0);
    spec.radiation_resist = (spec.radiation_resist + modifiers.radiation_resist).clamp(0.0, 100.0);
    spec.temp_min += modifiers.temp_min;
    spec.temp_max = (spec.temp_max + modifiers.temp_max).max(spec.temp_min);
    spec.mutation_risk = (spec.mutation_risk + modifiers.mutation_risk).clamp(0.0, 1.0);
}

/// 宜居指数按一位小数（`{:.1}`）显示时用的值。没过胜利线、离线又不到半格的值会四舍五入成
/// 胜利线本身（79.96 写成 80.0），紧挨着“未达胜利线”自相矛盾；这一小段压到线下一格。
/// 其余的值原样返回，和直接 `{:.1}` 显示的一样，所以各个界面只要都经过这里就对得上。
pub fn shown_habitability(value: f64) -> f64 {
    if value < HABITABILITY_WIN_THRESHOLD {
        value.min(HABITABILITY_WIN_THRESHOLD - 0.1)
    } else {
        value
    }
}

fn event(
    turn: u32,
    source_module: SourceModule,
    memory_weight: f64,
    fact_en: String,
    display_zh: String,
) -> WorldEvent {
    WorldEvent {
        turn,
        source_module,
        fact_en,
        display_zh,
        memory_weight,
    }
}

fn ending_event(turn: u32, ending: Ending) -> WorldEvent {
    match ending {
        // 和期满一样保留一位小数：取整会把 80.6 写成 81，和 HUD、结局画面上的 80.6 对不上。
        // 胜利时的值已经过线，进位也不会让它和胜利线自相矛盾，不用经过 shown_habitability。
        Ending::Terraformed { habitability, .. } => event(
            turn,
            SourceModule::Orchestrator,
            ENDING_WEIGHT,
            format!(
                "Project concluded in year {turn}: habitability reached {habitability:.1}, the planet is declared habitable."
            ),
            format!("第 {turn} 年宜居指数达到 {habitability:.1}：星球宣告宜居，改造工程完成"),
        ),
        Ending::Deadline {
            habitability,
            best_habitability,
        } => {
            // 和 HUD、结局画面一样保留一位小数：取整会把 79.6 写成 80，紧挨着“未达胜利线”。
            // 一位小数也会把 79.96 进位成 80.0，所以和它们一样经过 shown_habitability。
            let shown = shown_habitability(habitability);
            let best = shown_habitability(best_habitability);
            event(
                turn,
                SourceModule::Orchestrator,
                ENDING_WEIGHT,
                format!(
                    "The {MVP_TOTAL_TURNS}-year project window closed with habitability {shown:.1} (best {best:.1})."
                ),
                format!(
                    "{MVP_TOTAL_TURNS} 年项目期满：宜居指数 {shown:.1}（最高 {best:.1}），未达胜利线"
                ),
            )
        }
    }
}

/// 这条事件是不是 eco_sim 点名 `strain` 的那一句：开头、`'名字' (编号)`、接续都要从句首起逐字对上。
/// LLM 写的补丁说明排在接续之后，碰不到句首这一段。
fn names_strain(line: &WorldEvent, strain: &StrainSpec) -> bool {
    let tag = format!("'{}' ({})", strain.name, strain.id);
    line.source_module == SourceModule::EcoSim
        && STRAIN_FACTS.iter().any(|&(lead, follow)| {
            line.fact_en
                .strip_prefix(lead)
                .and_then(|rest| rest.strip_prefix(tag.as_str()))
                .is_some_and(|rest| rest.starts_with(follow))
        })
}

/// 这条事件是不是 eco_sim 报 `design_id` 的一枚探针坠毁。这一句里只有名字是变的，
/// 编号紧挨着固定的句尾，所以锚住句首和句尾就够了：名字里写什么都改不了结尾的编号。
fn reports_probe_crash(line: &WorldEvent, design_id: &str) -> bool {
    let (lead, follow) = PROBE_CRASH_FACT;
    line.source_module == SourceModule::EcoSim
        && line.fact_en.starts_with(lead)
        && line.fact_en.ends_with(&format!("' ({design_id}){follow}"))
}
