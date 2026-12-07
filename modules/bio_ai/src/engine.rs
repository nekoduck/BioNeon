//! `IBioAIEngine` 的实现：两条流水线，步骤顺序与方案的接口注释一致。
//!
//! - 基因魔改：英文摘要（LLM）→ Jev 单次 Fan-Out → Code 按阈值路由
//!   → 通过则 LLM 生成结构化补丁 → Code 钳制数值并计入 Jev 判的惩罚。
//! - 生态突变：Code 先算事实 → Jev 单次 Fan-Out 判选择压力 → 不过线返回 `None`
//!   → 过线则 LLM 发明突变体 → Code 钳制 → Jev 质检事实一致性。
//!
//! 引擎不保存任何状态，也不依赖 `eco_sim`：输入只有接口传进来的快照。
//! AI 调用失败一律在内部降级：魔改返回 `Unavailable`，突变返回 `None`。

use contracts::{
    GeneJevVerdict, IBioAIEngine, MutationEvent, PlanetDelta, PlanetSnapshot, SourceModule,
    StrainPatch, StrainSpec, StrainSynthesisResult, SynthesisOutcome, WorldEvent,
};

use crate::drafts::{self, IdeaSummaryDraft, MutationDraft, PatchDraft};
use crate::facts::{Crisis, PressureFacts};
use crate::live::{FallbackLlm, LiveDeepSeek, LiveJev, LiveLlm};
use crate::policy::{self, ClampNote};
use crate::ports::{AiError, JevJudge, LlmGenerator};
use crate::prompts::{self, keys};
use crate::scripted::{ScriptedJev, ScriptedLlm};
use crate::trace::{TraceLog, TracedJev, TracedLlm};

/// 驳回“许愿式无敌词条”时的科学家吐槽（方案原话）。
const CHEAT_QUIP_ZH: &str = "Dr. Chen：“总工，热力学第二定律不答应白嫖能量。”";
/// 驳回“纯魔法”时的科学家吐槽。
const IMPLAUSIBLE_QUIP_ZH: &str =
    "Dr. Vance：“这已经不是合成生物学，是魔法。连我都不敢往申请书上写。”";

// 各类事件的记忆权重 (0-1)。
const SYNTHESIS_WEIGHT: f64 = 0.5;
const REJECTION_WEIGHT: f64 = 0.3;
const CLAMP_WEIGHT: f64 = 0.1;
const LETHAL_PENALTY_WEIGHT: f64 = 0.6;
const ETHICS_WEIGHT: f64 = 0.7;

/// AI 基因工坊与生态涌现引擎。
pub struct BioAiEngine {
    jev: Box<dyn JevJudge>,
    llm: Box<dyn LlmGenerator>,
}

impl BioAiEngine {
    /// 用给定的 Jev 与 LLM 实现装配引擎。
    pub fn new(jev: Box<dyn JevJudge>, llm: Box<dyn LlmGenerator>) -> Self {
        Self { jev, llm }
    }

    /// 硬编码阶段的装配：剧本 Jev + 剧本 LLM，不发任何网络请求。
    pub fn scripted() -> Self {
        Self::new(Box::new(ScriptedJev), Box::new(ScriptedLlm::default()))
    }

    /// 同 [`BioAiEngine::scripted`]，并记录每一次 AI 调用，供体验台展示原始问答与耗时。
    pub fn scripted_with_trace() -> (Self, TraceLog) {
        let log = TraceLog::new();
        let engine = Self::new(
            Box::new(TracedJev::new(Box::new(ScriptedJev), log.clone())),
            Box::new(TracedLlm::new(
                Box::new(ScriptedLlm::default()),
                "剧本",
                log.clone(),
            )),
        );
        (engine, log)
    }

    /// 真实 AI 装配：Jev 读 `JEV_KEY`、LLM 读 `CLAUDE_KEY`，走官方 HTTP 端点。
    /// 配了 `DPSK_KEY` 时，Claude 被拒答的生成请求由 DeepSeek 兜底。
    pub fn live_from_env() -> Result<Self, AiError> {
        Ok(Self::new(Box::new(LiveJev::from_env()?), live_llm(None)?))
    }

    /// 同 [`BioAiEngine::live_from_env`]，并记录每一次真实 AI 调用，供体验台展示原始问答与耗时。
    pub fn live_from_env_with_trace() -> Result<(Self, TraceLog), AiError> {
        let log = TraceLog::new();
        let jev = LiveJev::from_env()?;
        let llm = live_llm(Some(&log))?;
        let engine = Self::new(Box::new(TracedJev::new(Box::new(jev), log.clone())), llm);
        Ok((engine, log))
    }

    /// 魔改第 1 步：LLM 把中文脑洞整理成英文摘要。
    fn summarize(&self, base: &StrainSpec, idea_zh: &str) -> Result<String, AiError> {
        let json = self.llm.generate(&prompts::summarize_idea(base, idea_zh))?;
        let draft: IdeaSummaryDraft = drafts::parse(&json)?;
        Ok(draft.summary_en.trim().to_owned())
    }

    /// 魔改第 2 步：Jev 单次 Fan-Out，五个问题一次问完。
    fn judge_gene(
        &self,
        base: &StrainSpec,
        planet: &PlanetSnapshot,
        summary_en: &str,
    ) -> Result<GeneJevVerdict, AiError> {
        let answers = self
            .jev
            .fan_out(&prompts::gene_eval(base, planet, summary_en))?;
        let levels = prompts::GENE_SCORE_LEVELS;
        Ok(GeneJevVerdict {
            is_godmode_cheat: answers.noul(keys::IS_GODMODE_CHEAT)?,
            scientific_plausibility: answers.score(keys::SCIENTIFIC_PLAUSIBILITY, levels)?,
            atp_penalty_tier: answers.score(keys::ATP_PENALTY_TIER, levels)?,
            mutation_instability: answers.score(keys::MUTATION_INSTABILITY, levels)?,
            ethical_controversy: answers.noul(keys::ETHICAL_CONTROVERSY)?,
        })
    }

    /// 魔改第 4 步：LLM 生成结构化补丁草稿。
    fn design_patch(
        &self,
        base: &StrainSpec,
        planet: &PlanetSnapshot,
        summary_en: &str,
        idea_zh: &str,
        verdict: &GeneJevVerdict,
    ) -> Result<PatchDraft, AiError> {
        let request = prompts::design_patch(base, planet, summary_en, idea_zh, verdict);
        drafts::parse(&self.llm.generate(&request)?)
    }
}

impl IBioAIEngine for BioAiEngine {
    fn synthesize_custom_strain(
        &self,
        base_strain: &StrainSpec,
        player_idea_zh: &str,
        planet_ctx: &PlanetSnapshot,
    ) -> StrainSynthesisResult {
        let turn = planet_ctx.turn;
        let idea_zh = player_idea_zh.trim();
        if idea_zh.is_empty() {
            // 没有脑洞可合成：不为空输入花一次 AI 调用。
            return StrainSynthesisResult {
                outcome: SynthesisOutcome::Unavailable,
                verdict: None,
                rejection_reason_zh: Some("没有收到魔改脑洞，基因工坊没有开工。".to_owned()),
                patch: None,
                strain: None,
                events: Vec::new(),
            };
        }

        // 1. 英文摘要：Jev 只看精简英文。
        let summary_en = match self.summarize(base_strain, idea_zh) {
            Ok(summary) => summary,
            Err(error) => return unavailable(None, "整理英文摘要", &error),
        };

        // 2. Jev 并发判合理性 / 作弊 / ATP 惩罚 / 变异率。
        let verdict = match self.judge_gene(base_strain, planet_ctx, &summary_en) {
            Ok(verdict) => verdict,
            Err(error) => return unavailable(None, "Jev 评估", &error),
        };

        // 3. Code 按阈值路由：不通过就到此为止，不调 LLM。
        if verdict.is_godmode_cheat > policy::GODMODE_REJECT_THRESHOLD {
            let ground_en = format!(
                "as a zero-cost wish (Jev godmode probability {:.2})",
                verdict.is_godmode_cheat
            );
            return rejected(
                SynthesisOutcome::RejectedAsCheat,
                CHEAT_QUIP_ZH,
                &ground_en,
                verdict,
                turn,
                base_strain,
                &summary_en,
            );
        }
        if verdict.scientific_plausibility < policy::MIN_PLAUSIBILITY {
            let ground_en = format!(
                "as pure magic (Jev plausibility {}/{})",
                verdict.scientific_plausibility,
                prompts::GENE_SCORE_LEVELS
            );
            return rejected(
                SynthesisOutcome::RejectedAsImplausible,
                IMPLAUSIBLE_QUIP_ZH,
                &ground_en,
                verdict,
                turn,
                base_strain,
                &summary_en,
            );
        }

        // 4. 通过：LLM 生成结构化补丁。
        let draft = match self.design_patch(base_strain, planet_ctx, &summary_en, idea_zh, &verdict)
        {
            Ok(draft) => draft,
            Err(error) => return unavailable(Some(verdict), "LLM 合成补丁", &error),
        };

        // 5. Code 钳制 LLM 的数值，再加上 Jev 判的惩罚。惩罚不经过钳制：致命档必须原样生效。
        let (mut modifiers, clamp_notes) =
            policy::clamp_modifiers(&draft.modifiers.into(), &policy::SYNTHESIS_LIMITS);
        let atp_penalty = policy::atp_penalty(verdict.atp_penalty_tier);
        modifiers.atp_cost += atp_penalty;
        modifiers.mutation_risk += policy::mutation_risk_penalty(verdict.mutation_instability);

        let patch = StrainPatch {
            target_strain_id: base_strain.id.clone(),
            trait_name_zh: draft.trait_name_zh,
            mechanism_zh: draft.mechanism_zh,
            hidden_side_effect_zh: draft.hidden_side_effect_zh,
            fact_en: draft.fact_en,
            modifiers,
        };
        let mut strain = policy::apply_modifiers(base_strain, &modifiers);
        strain.name = format!("{}·{}", base_strain.name, patch.trait_name_zh);
        strain.custom_mod_text = if base_strain.custom_mod_text.is_empty() {
            idea_zh.to_owned()
        } else {
            format!("{}；{idea_zh}", base_strain.custom_mod_text)
        };

        let mut events = vec![bio_event(
            turn,
            SYNTHESIS_WEIGHT,
            format!(
                "Gene workshop spliced a custom trait into strain {}: it {} (ATP cost {:.1} -> {:.1}).",
                base_strain.id,
                patch.fact_en.trim_end_matches('.'),
                base_strain.atp_cost,
                strain.atp_cost,
            ),
            format!(
                "基因工坊为 {} 合成性状「{}」：{}",
                base_strain.name, patch.trait_name_zh, patch.mechanism_zh
            ),
        )];
        events.extend(clamp_notes.iter().map(|note| clamp_event(turn, note)));
        if verdict.atp_penalty_tier >= policy::LETHAL_ATP_TIER {
            events.push(bio_event(
                turn,
                LETHAL_PENALTY_WEIGHT,
                format!(
                    "The metabolic burden of the modification was rated extreme (tier {}): \
                     ATP cost raised by {atp_penalty:.1}, the strain will starve on landing.",
                    verdict.atp_penalty_tier
                ),
                format!(
                    "代谢负担被评为第 {} 档：ATP 能耗追加 {atp_penalty:.1}，这株菌落地就会饿死",
                    verdict.atp_penalty_tier
                ),
            ));
        }
        if verdict.ethical_controversy > policy::ETHICS_FLAG_THRESHOLD {
            events.push(bio_event(
                turn,
                ETHICS_WEIGHT,
                format!(
                    "Bioethics watchdogs are likely to call the modification of strain {} \
                     reckless (probability {:.2}).",
                    base_strain.id, verdict.ethical_controversy
                ),
                format!(
                    "伦理风险：地球的生物伦理监督机构多半会认为这项改造鲁莽危险（概率 {:.2}）",
                    verdict.ethical_controversy
                ),
            ));
        }

        StrainSynthesisResult {
            outcome: SynthesisOutcome::Synthesized,
            verdict: Some(verdict),
            rejection_reason_zh: None,
            patch: Some(patch),
            strain: Some(strain),
            events,
        }
    }

    fn evaluate_and_spawn_mutation(
        &self,
        planet_ctx: &PlanetSnapshot,
        delta: &PlanetDelta,
        active_strains: &[StrainSpec],
    ) -> Option<MutationEvent> {
        // 1. Code 先算事实。没有活着的工程菌就没有可突变的对象，不必问 Jev。
        let facts = PressureFacts::compute(planet_ctx, delta, active_strains);
        facts.living().next()?;

        // 2. 混合触发的“先算”：明显平静由 Code 直接压制，连 Jev 都不调。
        let crisis = facts.crisis();
        if crisis == Crisis::Calm {
            return None;
        }

        // 3. Jev 单次 Fan-Out：选择压力 / 突变方向 / 崩溃风险。
        let answers = self.jev.fan_out(&prompts::mutation_pressure(&facts)).ok()?;
        let selection_pressure = answers.noul(keys::ESCALATE_MUTATION).ok()?;

        // 4. 是否唤醒、按哪个方向：明显危机 Code 拍板，中间地带看 Jev 的选择压力过不过唤醒线；
        //    方向由 Jev 判，Jev 给不出具体方向时用危机对应的保底方向（规则见 `Crisis::wake`）。
        let jev_direction = answers
            .choice(keys::MUTATION_DIRECTION)
            .ok()
            .and_then(prompts::direction_from_choice);
        let direction = crisis.wake(selection_pressure, jev_direction)?;
        let collapse_risk = answers
            .score(keys::COLLAPSE_RISK, prompts::COLLAPSE_RISK_LEVELS)
            .ok()?;

        // 5. 过线：唤醒 LLM 发明突变体。Code 的危机裁定一并交给它，作为叙事的落点。
        let request = prompts::invent_mutation(&facts, crisis, direction, collapse_risk);
        let draft: MutationDraft = drafts::parse(&self.llm.generate(&request).ok()?).ok()?;

        // 6. Code：只留打在活着的菌株上的补丁，数值钳进区间。
        let patches: Vec<StrainPatch> = draft
            .patches
            .into_iter()
            .filter(|patch| facts.is_living(&patch.target_strain_id))
            .map(|patch| {
                let (modifiers, _) =
                    policy::clamp_modifiers(&patch.modifiers.into(), &policy::MUTATION_LIMITS);
                StrainPatch {
                    target_strain_id: patch.target_strain_id,
                    trait_name_zh: patch.trait_name_zh,
                    mechanism_zh: patch.mechanism_zh,
                    hidden_side_effect_zh: patch.hidden_side_effect_zh,
                    fact_en: patch.fact_en,
                    modifiers,
                }
            })
            .collect();

        // 7. Jev 质检：违背星球事实或提到已灭绝菌株的产出不进账本。
        let quality = self
            .jev
            .fan_out(&prompts::mutation_qc(&facts, &draft.fact_en))
            .ok()?;
        let contradicts_facts = quality.noul(keys::CONTRADICTS_PLANET_FACTS).ok()?;
        let mentions_extinct = quality.noul(keys::MENTIONS_EXTINCT_SPECIES).ok()?;
        if contradicts_facts > policy::QC_REJECT_THRESHOLD
            || mentions_extinct > policy::QC_REJECT_THRESHOLD
        {
            return None;
        }

        Some(MutationEvent {
            turn: delta.turn,
            direction,
            selection_pressure,
            collapse_risk,
            name_zh: draft.name_zh,
            description_zh: draft.description_zh,
            fact_en: draft.fact_en,
            patches,
        })
    }
}

/// 装配真实 LLM 生成器：主模型 Claude，配了 `DPSK_KEY` 时再叠一层 DeepSeek 兜底。
///
/// `log` 为 `Some` 时，主、兜底各自单独记录到调用轨迹，兜底切换在体验台里看得见；组合层
/// [`FallbackLlm`] 本身不单独记一条。没配兜底 key 就只有主模型。
fn live_llm(log: Option<&TraceLog>) -> Result<Box<dyn LlmGenerator>, AiError> {
    fn traced(
        inner: Box<dyn LlmGenerator>,
        source: &str,
        log: Option<&TraceLog>,
    ) -> Box<dyn LlmGenerator> {
        match log {
            Some(log) => Box::new(TracedLlm::new(inner, source, log.clone())),
            None => inner,
        }
    }

    let claude = traced(Box::new(LiveLlm::from_env()?), "Claude", log);
    match LiveDeepSeek::from_env() {
        Ok(deepseek) => {
            let deepseek = traced(Box::new(deepseek), "DeepSeek（兜底）", log);
            Ok(Box::new(FallbackLlm::new(claude, deepseek)))
        }
        // 没配 DPSK_KEY：没有兜底，只有主模型。拒答仍按“没有产出”降级。
        Err(_) => Ok(claude),
    }
}

fn bio_event(turn: u32, memory_weight: f64, fact_en: String, display_zh: String) -> WorldEvent {
    WorldEvent {
        turn,
        source_module: SourceModule::BioAi,
        fact_en,
        display_zh,
        memory_weight,
    }
}

fn clamp_event(turn: u32, note: &ClampNote) -> WorldEvent {
    bio_event(
        turn,
        CLAMP_WEIGHT,
        format!(
            "Safety clamp limited the proposed {} change from {:+.2} to {:+.2}.",
            note.field.name_en(),
            note.raw,
            note.clamped
        ),
        format!(
            "Code 数值钳制：{} {:+.2} → {:+.2}",
            note.field.name_zh(),
            note.raw,
            note.clamped
        ),
    )
}

/// AI 没能完成某一步：本次魔改没有产出。
fn unavailable(
    verdict: Option<GeneJevVerdict>,
    step_zh: &str,
    error: &AiError,
) -> StrainSynthesisResult {
    StrainSynthesisResult {
        outcome: SynthesisOutcome::Unavailable,
        verdict,
        rejection_reason_zh: Some(format!("基因合成没有完成，卡在“{step_zh}”：{error}")),
        patch: None,
        strain: None,
        events: Vec::new(),
    }
}

/// 驳回：记一条事件，附科学家吐槽。
fn rejected(
    outcome: SynthesisOutcome,
    quip_zh: &str,
    ground_en: &str,
    verdict: GeneJevVerdict,
    turn: u32,
    base: &StrainSpec,
    summary_en: &str,
) -> StrainSynthesisResult {
    let event = bio_event(
        turn,
        REJECTION_WEIGHT,
        format!(
            "Gene workshop rejected a custom modification of strain {} {ground_en}: {summary_en}",
            base.id
        ),
        format!("基因工坊驳回了对 {} 的魔改。{quip_zh}", base.name),
    );
    StrainSynthesisResult {
        outcome,
        verdict: Some(verdict),
        rejection_reason_zh: Some(quip_zh.to_owned()),
        patch: None,
        strain: None,
        events: vec![event],
    }
}
