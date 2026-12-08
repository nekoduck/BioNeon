//! `ITurnOrchestrator` 的实现：中央状态机 + 事件账本，五步时序与方案一致。
//!
//! ① 战前备战（`design_strain` / `customize_strain` / `launch`）
//! → ② `eco_sim.step_turn()`，带上一年写进账本的突变补丁
//! → ③ `bio_ai.evaluate_and_spawn_mutation()`，补丁写进账本、下一年生效
//! → ④ `earth_ai.settle_turn_pr_and_finance()`
//! → ⑤ 触发质询就停在危机上，由 `answer_crisis` 调 `run_crisis_hearing_round()` 逐轮作答；
//!    答完（或没有危机）收尾这一年：每 3 回合 `prune_long_term_memories()`、判定结局、进入下一年。
//!
//! 编排器只做三件事：按顺序调接口、把各模块的产出记进账本、按规则表（`rules` / `endings`）
//! 处理模块之外的事（发射费、菌株 ID、商业菌株、结局）。它不改任何模块算出来的数。

use bio_ai::BioAiEngine;
use contracts::{
    CommandRejection, CrisisKind, GamePhase, GameView, HearingExchange, IBioAIEngine,
    IEarthAIEngine, IEcoSimEngine, ITurnOrchestrator, LaunchRecord, MutationDirection,
    MutationEvent, PayloadTier, PlanetDelta, PlanetSnapshot, RejectionReason, SourceModule,
    StrainCategory, StrainDesign, StrainPatch, StrainSpec, SynthesisOutcome, SynthesisRecord,
    TurnReport, WorldEvent,
};
use earth_ai::EarthAiEngine;
use earth_ai::ledger::{CapitalCondition, CovenantTerms};
use eco_sim::EcoSimEngine;

use crate::session::{EcoCommand, Session};
use crate::{endings, rules, save, view, workshop};

/// 主循环编排器。三个引擎都是 trait object，可以分别换实现。
pub struct TurnOrchestrator {
    eco: Box<dyn IEcoSimEngine>,
    bio: Box<dyn IBioAIEngine>,
    earth: Box<dyn IEarthAIEngine>,
    session: Session,
}

impl TurnOrchestrator {
    /// 用给定的三个引擎装配，并以 `seed` 开一局。
    pub fn new(
        mut eco: Box<dyn IEcoSimEngine>,
        bio: Box<dyn IBioAIEngine>,
        earth: Box<dyn IEarthAIEngine>,
        seed: u64,
    ) -> Self {
        let planet = eco.init_planet(seed);
        Self {
            eco,
            bio,
            earth,
            session: Session::new(seed, planet),
        }
    }

    /// 硬编码阶段的装配：真实的阶段一仿真（它本来就是纯确定性 Code）
    /// + 阶段二、三的硬编码剧本后端。不发任何网络请求，同样的操作每次结果一样。
    pub fn scripted(seed: u64) -> Self {
        Self::new(
            Box::new(EcoSimEngine::new(seed)),
            Box::new(BioAiEngine::scripted()),
            Box::new(EarthAiEngine::scripted()),
            seed,
        )
    }

    /// 真实 AI 装配：阶段二、三接真实 Jev / LLM（读环境变量里的 key）。装配失败时返回原因。
    pub fn live_from_env(seed: u64) -> Result<Self, String> {
        let bio = BioAiEngine::live_from_env().map_err(|error| error.to_string())?;
        let earth = EarthAiEngine::live_from_env().map_err(|error| error.to_string())?;
        Ok(Self::new(
            Box::new(EcoSimEngine::new(seed)),
            Box::new(bio),
            Box::new(earth),
            seed,
        ))
    }

    /// 备战阶段才能做的事，先过这一关。
    fn require_planning(&self, action_zh: &str) -> Result<(), CommandRejection> {
        let message = match self.session.phase {
            GamePhase::Planning => return Ok(()),
            GamePhase::Crisis => format!("质询还没答完，现在不能{action_zh}：先回应质询方"),
            GamePhase::Over => format!("这一局已经结束，不能{action_zh}：读档或者开新局"),
        };
        Err(reject(RejectionReason::WrongPhase, message))
    }

    /// 调 `deploy_strain`，并记进指令流水和在途清单。
    fn deploy(&mut self, strain: StrainSpec, payload_tier: PayloadTier) {
        self.eco.deploy_strain(strain.clone(), payload_tier);
        self.session.eco_log.push(EcoCommand::Deploy {
            strain: strain.clone(),
            payload_tier,
        });
        if !self
            .session
            .in_transit
            .iter()
            .any(|carried| carried.id == strain.id)
        {
            self.session.in_transit.push(strain);
        }
    }

    /// 把这一年的仿真结果记进账本：补丁、各菌株的存量、新着陆的菌株、星球快照。
    ///
    /// 接口不提供回读在轨菌株的方法，账本里的菌株靠这里跟上：补丁按与 `eco_sim` 相同的
    /// 取值规则加到同一株菌上，存量取 `PlanetDelta::strain_biomass`，第一次出现在其中的
    /// 菌株就是这一年着陆的（坠毁的探针不会出现）。
    fn record_step(
        &mut self,
        planet: &PlanetSnapshot,
        delta: &PlanetDelta,
        patches: &[StrainPatch],
    ) {
        let strains = &mut self.session.ledger.strains;
        for patch in patches {
            if let Some(strain) = strains
                .iter_mut()
                .find(|strain| strain.id == patch.target_strain_id)
            {
                *strain = bio_ai::policy::apply_modifiers(strain, &patch.modifiers);
            }
        }
        for change in &delta.strain_biomass {
            match strains
                .iter_mut()
                .find(|strain| strain.id == change.strain_id)
            {
                Some(strain) => strain.biomass = change.after,
                None => {
                    if let Some(landed) = self
                        .session
                        .in_transit
                        .iter()
                        .find(|carried| carried.id == change.strain_id)
                    {
                        strains.push(StrainSpec {
                            biomass: change.after,
                            ..landed.clone()
                        });
                    }
                }
            }
        }
        self.session.in_transit.clear();
        self.session.ledger.planet = planet.clone();
    }

    /// “塞入商业菌株”是宽限的价码，跟着那份对赌走：对赌了结（达标解除、到期扣款、撤资）
    /// 或者换成了不带这项条件的新条款，还没兑现的商业菌株就不用再带了。
    fn drop_lapsed_commercial_rider(&mut self) {
        if self.session.commercial_rider_due
            && !requires_commercial_strain(&self.session.ledger.earth.active_covenant)
        {
            self.session.commercial_rider_due = false;
        }
    }

    /// 把当年的战报刷新到最新：事件、地球账本、是否还在等辩护。
    fn refresh_report(&mut self) {
        let events = self.session.event_ledger[self.session.turn_events_from..].to_vec();
        let earth = self.session.ledger.earth.clone();
        let covenant_zh = view::covenant_zh(&earth);
        let promises_zh = view::promises_zh(&earth, &self.session.pinned_memories());
        let awaiting_defense = self.session.crisis.is_some();
        if let Some(report) = self.session.reports.last_mut() {
            report.events = events;
            report.earth = earth;
            report.covenant_zh = covenant_zh;
            report.promises_zh = promises_zh;
            report.awaiting_defense = awaiting_defense;
        }
    }

    /// 第 ⑤ 步的后半：一年全部结算完之后的收尾。
    fn finish_turn(&mut self) {
        let turn = self.session.turn;
        let earth = self.session.ledger.earth.clone();

        // 败北条件要看“连续几个回合”，计数由编排器管。
        self.session.gov_collapse_streak = if earth.gov_trust <= rules::COLLAPSE_LEVEL {
            self.session.gov_collapse_streak + 1
        } else {
            0
        };
        self.session.hype_collapse_streak = if earth.public_hype <= rules::COLLAPSE_LEVEL {
            self.session.hype_collapse_streak + 1
        } else {
            0
        };

        // 记忆归档：每 3 回合把攒下的事件交给 earth_ai 裁剪，留下来的进核心记忆池。
        let mut memories_kept = None;
        if turn % rules::PRUNE_EVERY_TURNS == 0 && !self.session.unpruned().is_empty() {
            let recent = self.session.unpruned().to_vec();
            let kept = self.earth.prune_long_term_memories(&recent);
            self.session
                .ledger
                .pinned_memories
                .extend(kept.iter().cloned());
            self.session.unpruned_from = self.session.event_ledger.len();
            memories_kept = Some(kept);
        }

        // 结局。
        let ending = endings::judge(&self.session);
        if let Some(report) = &ending {
            let event = self.session.orchestrator_event(
                rules::ENDING_WEIGHT,
                endings::ending_en(report, &self.session.ledger.planet, earth.cash_musd),
                format!(
                    "结局 · {}：{}",
                    endings::ending_zh(report.ending),
                    report.summary_zh
                ),
            );
            self.session.event_ledger.push(event);
        }

        self.refresh_report();
        if let Some(report) = self.session.reports.last_mut() {
            report.memories_kept = memories_kept;
            report.ending = ending.clone();
        }

        match ending {
            Some(report) => {
                self.session.ending = Some(report);
                self.session.phase = GamePhase::Over;
            }
            None => {
                self.session.turn += 1;
                self.session.phase = GamePhase::Planning;
            }
        }
        self.session.syntheses_this_turn.clear();
        self.session.launches_this_turn.clear();
        self.session.turn_events_from = self.session.event_ledger.len();
    }

    /// 当年的战报（刚结算或刚更新过）。
    fn current_report(&self) -> Result<TurnReport, CommandRejection> {
        self.session.reports.last().cloned().ok_or_else(|| {
            reject(
                RejectionReason::WrongPhase,
                "还没有结算过任何回合".to_owned(),
            )
        })
    }
}

impl ITurnOrchestrator for TurnOrchestrator {
    fn new_game(&mut self, seed: u64) -> GameView {
        let planet = self.eco.init_planet(seed);
        self.session = Session::new(seed, planet);
        self.view()
    }

    fn view(&self) -> GameView {
        view::game_view(&self.session)
    }

    fn battle_report(&self) -> Vec<TurnReport> {
        self.session.reports.clone()
    }

    fn design_strain(
        &mut self,
        category: StrainCategory,
        gene_ids: &[String],
        name_zh: &str,
    ) -> Result<StrainDesign, CommandRejection> {
        self.require_planning("组装菌株")?;
        // 组装失败不占编号：先用下一个编号试装，成了再领号。
        let id = format!("strain-{}", self.session.next_design_number);
        let strain = workshop::assemble(&id, name_zh, category, gene_ids)
            .map_err(|reason| reject(RejectionReason::InvalidGenes, reason))?;
        self.session.next_design_id();
        let (viable, atp_overload) = self.eco.validate_strain_budget(&strain);
        let design = StrainDesign {
            strain,
            viable,
            atp_overload,
            base_design_id: None,
            custom_patch: None,
            launches: 0,
        };
        self.session.designs.push(design.clone());
        Ok(design)
    }

    fn customize_strain(
        &mut self,
        design_id: &str,
        idea_zh: &str,
    ) -> Result<SynthesisRecord, CommandRejection> {
        self.require_planning("提交魔改")?;
        let base = self
            .session
            .design(design_id)
            .ok_or_else(|| unknown_design(design_id))?
            .strain
            .clone();
        if idea_zh.trim().is_empty() {
            return Err(reject(
                RejectionReason::EmptyInput,
                "魔改的脑洞是空的：写一句你想让这株菌变成什么样".to_owned(),
            ));
        }

        // 合成不改菌株 ID（阶段二的约定），而魔改出来的是另一株菌：先给它预留一个新 ID 再送去合成，
        // 这样补丁和事件里写的都是新菌株。否则它上天时会被生态引擎当成原菌株的补给，魔改就白做了。
        // 合成被驳回时不占编号。
        let id = format!("strain-{}", self.session.next_design_number);
        let draft = StrainSpec {
            id: id.clone(),
            biomass: 0.0,
            ..base
        };

        // ① 战前备战 · M2：自由魔改当场合成。
        let result =
            self.bio
                .synthesize_custom_strain(&draft, idea_zh.trim(), &self.session.ledger.planet);
        self.session
            .event_ledger
            .extend(result.events.iter().cloned());

        let new_design_id = match (result.outcome, &result.strain) {
            (SynthesisOutcome::Synthesized, Some(strain)) => {
                self.session.next_design_id();
                let strain = StrainSpec {
                    id: id.clone(),
                    biomass: 0.0,
                    ..strain.clone()
                };
                let (viable, atp_overload) = self.eco.validate_strain_budget(&strain);
                self.session.designs.push(StrainDesign {
                    strain,
                    viable,
                    atp_overload,
                    base_design_id: Some(design_id.to_owned()),
                    custom_patch: result.patch.clone(),
                    launches: 0,
                });
                Some(id)
            }
            _ => None,
        };

        let record = SynthesisRecord {
            turn: self.session.turn,
            base_design_id: design_id.to_owned(),
            idea_zh: idea_zh.trim().to_owned(),
            result,
            new_design_id,
        };
        self.session.syntheses_this_turn.push(record.clone());
        Ok(record)
    }

    fn launch(
        &mut self,
        design_id: &str,
        payload_tier: PayloadTier,
    ) -> Result<LaunchRecord, CommandRejection> {
        self.require_planning("发射")?;
        let strain = self
            .session
            .design(design_id)
            .ok_or_else(|| unknown_design(design_id))?
            .strain
            .clone();
        let fee = rules::launch_fee(payload_tier);
        let tier_zh = rules::tier_zh(payload_tier);
        let cash = self.session.ledger.earth.cash_musd;
        if cash < fee {
            return Err(reject(
                RejectionReason::InsufficientCash,
                format!("现金只有 {cash:.0} M$，付不起这发{tier_zh}的发射费 {fee:.0} M$"),
            ));
        }

        // ① 战前备战 · M1：扣发射费，投放。
        self.session.ledger.earth.cash_musd -= fee;
        let cash_after = self.session.ledger.earth.cash_musd;
        self.deploy(strain.clone(), payload_tier);
        if let Some(design) = self
            .session
            .designs
            .iter_mut()
            .find(|design| design.strain.id == design_id)
        {
            design.launches += 1;
        }
        let (a_tier_en, tier_en) = match payload_tier {
            PayloadTier::Probe => ("a probe", "probe"),
            PayloadTier::Ark => ("an ark", "ark"),
        };
        let launched = self.session.orchestrator_event(
            rules::LAUNCH_WEIGHT,
            format!(
                "Launched {a_tier_en} carrying strain '{}' ({}) for {fee:.0} M$; cash {cash_after:.0} M$.",
                strain.name, strain.id
            ),
            format!(
                "发射{tier_zh}：{}，发射费 {fee:.0} M$，现金剩 {cash_after:.0} M$",
                strain.name
            ),
        );
        self.session.event_ledger.push(launched);

        // 资方开过“塞入商业菌株”的条件：这一发捎上它，条件就此兑现。
        let commercial_rider_zh = if self.session.commercial_rider_due {
            self.session.commercial_rider_due = false;
            let rider = rules::commercial_strain();
            self.deploy(rider.clone(), payload_tier);
            let carried = self.session.orchestrator_event(
                rules::COMMERCIAL_RIDER_WEIGHT,
                format!(
                    "As ApexVC required at the covenant review, the {tier_en} also carried the \
                     investors' proprietary commercial strain '{}' ({}), an oxygen-producing \
                     cyanobacterium.",
                    rider.name, rider.id
                ),
                format!(
                    "按 ApexVC 在质询里开的条件，这发{tier_zh}捎上了参股公司的商业菌株「{}」（会产氧）",
                    rider.name
                ),
            );
            self.session.event_ledger.push(carried);
            Some(rider.name)
        } else {
            None
        };

        let record = LaunchRecord {
            turn: self.session.turn,
            design_id: design_id.to_owned(),
            strain_name: strain.name,
            payload_tier,
            fee_musd: fee,
            cash_after_musd: cash_after,
            commercial_rider_zh,
        };
        self.session.launches_this_turn.push(record.clone());
        Ok(record)
    }

    fn execute_turn(&mut self, pr_statement_zh: &str) -> Result<TurnReport, CommandRejection> {
        self.require_planning("结算本回合")?;
        let turn = self.session.turn;
        let statement = pr_statement_zh.trim();

        // ② 客观物理推演 · M1：上一年写进账本的突变补丁在这一年开头生效。
        let patches = std::mem::take(&mut self.session.pending_patches);
        let (planet, delta, eco_events) = self
            .eco
            .step_turn((!patches.is_empty()).then(|| patches.clone()));
        self.session.eco_log.push(EcoCommand::Step {
            patches: patches.clone(),
        });
        self.record_step(&planet, &delta, &patches);
        self.session.event_ledger.extend(eco_events);

        // ③ 外星生态涌现 · M2：拿 M1 算出的真实变化量评估突变；补丁立即写进账本，下一年生效。
        let mutation =
            self.bio
                .evaluate_and_spawn_mutation(&planet, &delta, &self.session.ledger.strains);
        if let Some(mutation) = &mutation {
            self.session
                .pending_patches
                .extend(mutation.patches.iter().cloned());
            self.session.event_ledger.push(mutation_event(mutation));
        }

        // ④ 地球结算与舆论 · M3：客观变化量 + 玩家发言 + 核心记忆。
        let pinned = self.session.pinned_memories();
        let outcome = self.earth.settle_turn_pr_and_finance(
            &self.session.ledger.earth,
            &planet,
            &delta,
            statement,
            &pinned,
        );
        self.session.ledger.earth = outcome.earth.clone();
        self.session
            .event_ledger
            .extend(outcome.events.iter().cloned());
        self.session.crisis = outcome.crisis.clone();
        self.drop_lapsed_commercial_rider();

        self.session.reports.push(TurnReport {
            turn,
            syntheses: self.session.syntheses_this_turn.clone(),
            launches: self.session.launches_this_turn.clone(),
            applied_patches: patches,
            planet_look: view::planet_look(&planet, self.session.engineered_biomass()),
            habitability_items: view::habitability_items(&planet),
            planet,
            planet_delta: delta,
            strains: self.session.ledger.strains.clone(),
            mutation,
            pr_statement_zh: statement.to_owned(),
            earth_outcome: outcome,
            hearing: Vec::new(),
            awaiting_defense: false,
            memories_kept: None,
            earth: self.session.ledger.earth.clone(),
            covenant_zh: String::new(),
            promises_zh: Vec::new(),
            events: Vec::new(),
            ending: None,
        });

        // ⑤ 危机中断：触发了质询就停在这里，等玩家的辩护；否则当场收尾。
        if self.session.crisis.is_some() {
            self.session.phase = GamePhase::Crisis;
            self.refresh_report();
        } else {
            self.finish_turn();
        }
        self.current_report()
    }

    fn answer_crisis(&mut self, defense_zh: &str) -> Result<TurnReport, CommandRejection> {
        let Some(ctx) = self
            .session
            .crisis
            .clone()
            .filter(|_| self.session.phase == GamePhase::Crisis)
        else {
            return Err(reject(
                RejectionReason::WrongPhase,
                "现在没有质询要回应".to_owned(),
            ));
        };
        let defense = defense_zh.trim();
        if defense.is_empty() {
            return Err(reject(
                RejectionReason::EmptyInput,
                "辩护是空的：想保持沉默，也请把那句话写出来（比如“无可奉告”）".to_owned(),
            ));
        }

        // ⑤ 危机中断 · M3：打一轮。
        let result = self.earth.run_crisis_hearing_round(&ctx, defense);
        self.session.ledger.earth = result.earth.clone();
        self.session
            .event_ledger
            .extend(result.events.iter().cloned());
        self.session.crisis = result.next_round.clone();
        let concluded = result.next_round.is_none();

        // ApexVC 同意宽限时可能开出“塞入商业菌株”：记下来，下一发火箭兑现。
        if concluded
            && ctx.kind == CrisisKind::VcCovenantReview
            && newly_requires_commercial_strain(
                &ctx.earth.active_covenant,
                &result.earth.active_covenant,
            )
        {
            self.session.commercial_rider_due = true;
        }
        self.drop_lapsed_commercial_rider();

        if let Some(report) = self.session.reports.last_mut() {
            report.hearing.push(HearingExchange {
                kind: ctx.kind,
                round: ctx.round,
                stake_musd: ctx.stake_musd,
                question_zh: ctx.opening_zh.clone(),
                defense_zh: defense.to_owned(),
                result,
            });
        }

        if concluded {
            self.finish_turn();
        } else {
            self.refresh_report();
        }
        self.current_report()
    }

    fn save(&self) -> String {
        save::write(&self.session)
    }

    fn load(&mut self, save: &str) -> Result<GameView, CommandRejection> {
        let session =
            save::read(save).map_err(|reason| reject(RejectionReason::BadSave, reason))?;
        let planet = save::rebuild_eco(self.eco.as_mut(), &session);
        if planet != session.ledger.planet {
            // 重放出来的星球和存档对不上（多半是仿真参数改过）：把当前这一局的星球放回去。
            save::rebuild_eco(self.eco.as_mut(), &self.session);
            return Err(reject(
                RejectionReason::BadSave,
                "存档里的星球和按存档重放出来的对不上：这份存档不是当前版本的仿真存的".to_owned(),
            ));
        }
        self.session = session;
        Ok(self.view())
    }
}

fn reject(reason: RejectionReason, message_zh: String) -> CommandRejection {
    CommandRejection { reason, message_zh }
}

fn unknown_design(design_id: &str) -> CommandRejection {
    reject(
        RejectionReason::UnknownDesign,
        format!("基因工坊里没有 {design_id} 这份设计"),
    )
}

/// 对赌条款现在带不带“塞入商业菌株”这项条件。
fn requires_commercial_strain(covenant: &str) -> bool {
    CovenantTerms::parse(covenant.trim()).is_some_and(|terms| {
        terms.final_notice && terms.condition == Some(CapitalCondition::CommercialStrain)
    })
}

/// 质询前后的对赌条款对比：这一场是不是新开出了“塞入商业菌株”的条件。
fn newly_requires_commercial_strain(covenant_before: &str, covenant_after: &str) -> bool {
    !requires_commercial_strain(covenant_before) && requires_commercial_strain(covenant_after)
}

/// 突变进事件账本时的样子。
fn mutation_event(mutation: &MutationEvent) -> WorldEvent {
    let direction_en = match mutation.direction {
        MutationDirection::Symbiosis => "symbiosis",
        MutationDirection::Predation => "predation",
        MutationDirection::RunawayGrowth => "runaway growth",
        MutationDirection::ParasiticEscape => "parasitic escape",
    };
    WorldEvent {
        turn: mutation.turn,
        source_module: SourceModule::BioAi,
        fact_en: format!(
            "Emergent mutation ({direction_en}, collapse risk {}/10): {}",
            mutation.collapse_risk, mutation.fact_en
        ),
        // 崩溃风险也写出来：英文事实里带着这个分，地球一侧的文案会引用它（“风险是 8/10”），
        // 左屏得让人查得到。
        display_zh: format!(
            "生态突变「{}」（生态崩溃风险 {}/10）：{}",
            mutation.name_zh, mutation.collapse_risk, mutation.description_zh
        ),
        memory_weight: rules::MUTATION_WEIGHT,
    }
}
