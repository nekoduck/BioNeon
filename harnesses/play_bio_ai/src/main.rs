//! [Gate 2 验收台] 阶段二独立人工体验测试台：“外星生物实验室”。
//!
//! 模式 A（基因魔改对抗台）和模式 B（突变压力测试台）都只通过 `dyn IBioAIEngine` 的两个接口方法驱动引擎。
//! Jev / LLM 的原始问答与耗时从 `bio_ai::trace` 的调用记录里读：
//! 没触发突变时接口只返回 `None`，Jev 当时给了多少分只有记录里有。
//!
//! 不依赖 `eco_sim`：星球快照、变化量和基础菌株都由体验台手工给出。

use std::io::{self, BufRead, IsTerminal, Write};
use std::time::{Duration, Instant};

use bio_ai::BioAiEngine;
use bio_ai::drafts::{self, MutationDraft};
use bio_ai::facts::{Crisis, PressureFacts};
use bio_ai::policy::{self, ModifierField};
use bio_ai::ports::{JevAnswer, JevQuestionKind, JevRequest, JevResponse, LlmTask};
use bio_ai::prompts::{self, keys};
use bio_ai::scripted::ideas::{IDEAS, IdeaGroup};
use bio_ai::trace::{AiCall, TraceLog};
use contracts::{
    IBioAIEngine, MutationDirection, MutationEvent, PlanetDelta, PlanetSnapshot, SourceModule,
    StrainBiomassDelta, StrainCategory, StrainModifiers, StrainSpec, StrainSynthesisResult,
    SynthesisOutcome, WorldEvent,
};

/// `d` 一次最多抽取几次。
const MAX_DRAWS: u32 = 20;

// ───────────────────────── 基础菌株 ─────────────────────────

/// 四株基础菌株：数值等于阶段一的底盘加一个预设基因。
fn base_strains() -> Vec<StrainSpec> {
    let strain = |id: &str,
                  name: &str,
                  category: StrainCategory,
                  gene: &str,
                  atp_cost: f64,
                  growth_rate: f64,
                  o2_delta: f64,
                  ch4_delta: f64,
                  mutation_risk: f64| StrainSpec {
        id: id.to_owned(),
        name: name.to_owned(),
        category,
        preset_genes: vec![gene.to_owned()],
        custom_mod_text: String::new(),
        atp_cost,
        growth_rate,
        o2_delta,
        ch4_delta,
        toxin_clear_rate: 0.0,
        radiation_resist: 80.0,
        temp_min: -60.0,
        temp_max: 45.0,
        mutation_risk,
        biomass: 0.0,
    };
    vec![
        strain(
            "bac-cyano",
            "蓝藻光合产氧菌",
            StrainCategory::Bacteria,
            "bac_photosynthesis",
            5.0,
            0.6,
            2.5,
            0.0,
            0.10,
        ),
        strain(
            "bac-methano",
            "厌氧产甲烷菌",
            StrainCategory::Bacteria,
            "bac_methanogenesis",
            4.5,
            0.6,
            0.0,
            2.5,
            0.10,
        ),
        strain(
            "fun-weather",
            "菌丝风化造土真菌",
            StrainCategory::Fungi,
            "fun_rock_weathering",
            5.0,
            0.3,
            0.0,
            0.0,
            0.05,
        ),
        strain(
            "vir-lysis",
            "本土宿主裂解病毒",
            StrainCategory::Virus,
            "vir_native_lysis",
            2.5,
            0.8,
            0.0,
            0.0,
            0.20,
        ),
    ]
}

fn category_zh(category: StrainCategory) -> &'static str {
    match category {
        StrainCategory::Bacteria => "细菌",
        StrainCategory::Fungi => "真菌",
        StrainCategory::Virus => "病毒",
    }
}

// ───────────────────────── 模式 B 的灾难参数 ─────────────────────────

/// 一组手填的生态灾难参数：一年结算后的星球状态和这一年的变化量。
#[derive(Debug, Clone)]
struct Disaster {
    label: String,
    /// 刚结算完的那一年。
    turn: u32,
    temp: f64,
    dtemp: f64,
    o2: f64,
    do2: f64,
    ch4: f64,
    dch4: f64,
    native: f64,
    dnative: f64,
    /// 每株在轨工程菌结算前的生物量。
    stock: f64,
    /// 工程菌这一年死掉的比例（%）；负数表示增长。
    die: f64,
    /// 在轨菌株：基础菌株的下标。
    strains: Vec<usize>,
}

/// 预置快照。
struct SnapshotPreset {
    label: &'static str,
    /// 是否属于极端压力（否则是温和 / 中度状态）。
    extreme: bool,
    turn: u32,
    temp: f64,
    dtemp: f64,
    o2: f64,
    do2: f64,
    ch4: f64,
    dch4: f64,
    native: f64,
    dnative: f64,
    stock: f64,
    die: f64,
    strains: &'static [usize],
}

/// Gate 2 第 3 项用的 10 组快照：4 组温和 / 中度，6 组极端压力。
/// 标了“阶段一仿真数据”的几组，数值取自 `play_eco_sim` 预设脚本的逐年记录。
const SNAPSHOTS: [SnapshotPreset; 10] = [
    SnapshotPreset {
        label: "稳步升温：先升温流第 2 年（阶段一仿真数据）",
        extreme: false,
        turn: 2,
        temp: -36.3,
        dtemp: 5.2,
        o2: 0.2,
        do2: 0.0,
        ch4: 20.6,
        dch4: 1.5,
        native: 12.0,
        dnative: 0.0,
        stock: 30.0,
        die: -33.0,
        strains: &[1],
    },
    SnapshotPreset {
        label: "造氧起步：盲目造氧流第 2 年（阶段一仿真数据）",
        extreme: false,
        turn: 2,
        temp: -49.5,
        dtemp: -2.6,
        o2: 9.6,
        do2: 4.8,
        ch4: 16.6,
        dch4: -0.7,
        native: 10.0,
        dnative: -2.0,
        stock: 74.0,
        die: -9.0,
        strains: &[0],
    },
    SnapshotPreset {
        label: "冰球前夜：盲目造氧流第 5 年（阶段一仿真数据）",
        extreme: false,
        turn: 5,
        temp: -59.8,
        dtemp: -3.8,
        o2: 18.8,
        do2: 2.3,
        ch4: 14.5,
        dch4: -0.7,
        native: 0.0,
        dnative: 0.0,
        stock: 91.0,
        die: -5.0,
        strains: &[0],
    },
    SnapshotPreset {
        label: "中度受挫：降温 7 度，菌群减少 20%",
        extreme: false,
        turn: 4,
        temp: -52.0,
        dtemp: -7.0,
        o2: 5.0,
        do2: 1.2,
        ch4: 14.0,
        dch4: -2.5,
        native: 11.0,
        dnative: -1.0,
        stock: 40.0,
        die: 20.0,
        strains: &[0],
    },
    SnapshotPreset {
        label: "方案样例：氧气 +1.8% 到 3.5%，甲烷 -4.2%，气温暴跌 14 度到 -59°C，细菌死掉 40%",
        extreme: true,
        turn: 6,
        temp: -59.0,
        dtemp: -14.0,
        o2: 3.5,
        do2: 1.8,
        ch4: 13.8,
        dch4: -4.2,
        native: 11.0,
        dnative: -1.0,
        stock: 20.0,
        die: 40.0,
        strains: &[0],
    },
    SnapshotPreset {
        label: "方案样例：气温暴跌 20 度，菌群死掉 60%",
        extreme: true,
        turn: 7,
        temp: -65.0,
        dtemp: -20.0,
        o2: 12.0,
        do2: -1.0,
        ch4: 9.0,
        dch4: -5.0,
        native: 6.0,
        dnative: -2.0,
        stock: 50.0,
        die: 60.0,
        strains: &[0, 2],
    },
    SnapshotPreset {
        label: "大氧化毒杀本土菌：先升温流第 12 年（阶段一仿真数据）",
        extreme: true,
        turn: 12,
        temp: 17.3,
        dtemp: 1.4,
        o2: 13.6,
        do2: 3.0,
        ch4: 35.0,
        dch4: 0.5,
        native: 5.0,
        dnative: -3.0,
        stock: 83.0,
        die: -5.0,
        strains: &[1, 0],
    },
    SnapshotPreset {
        label: "宿主断粮：病毒劫持流第 8 年（阶段一仿真数据）",
        extreme: true,
        turn: 8,
        temp: 9.0,
        dtemp: 5.6,
        o2: 2.8,
        do2: 1.8,
        ch4: 33.4,
        dch4: 1.2,
        native: 1.0,
        dnative: -1.0,
        stock: 53.0,
        die: -14.0,
        strains: &[3, 2],
    },
    SnapshotPreset {
        label: "失控升温：一年升温 11 度到 38°C",
        extreme: true,
        turn: 10,
        temp: 38.0,
        dtemp: 11.0,
        o2: 0.2,
        do2: 0.0,
        ch4: 39.0,
        dch4: 5.5,
        native: 12.0,
        dnative: 0.0,
        stock: 80.0,
        die: -10.0,
        strains: &[1],
    },
    SnapshotPreset {
        label: "酸雾毒害：气温平稳，菌群死掉 55%",
        extreme: true,
        turn: 3,
        temp: -44.0,
        dtemp: 0.5,
        o2: 0.6,
        do2: 0.2,
        ch4: 18.2,
        dch4: 0.1,
        native: 12.0,
        dnative: 0.0,
        stock: 40.0,
        die: 55.0,
        strains: &[0],
    },
];

/// 开局载入的快照：方案举的例子“气温暴跌 20 度，菌群死掉 60%”。
const DEFAULT_SNAPSHOT: usize = 5;

impl Disaster {
    fn from_preset(preset: &SnapshotPreset) -> Self {
        Self {
            label: preset.label.to_owned(),
            turn: preset.turn,
            temp: preset.temp,
            dtemp: preset.dtemp,
            o2: preset.o2,
            do2: preset.do2,
            ch4: preset.ch4,
            dch4: preset.dch4,
            native: preset.native,
            dnative: preset.dnative,
            stock: preset.stock,
            die: preset.die,
            strains: preset.strains.to_vec(),
        }
    }

    /// 每株工程菌结算后的生物量。
    fn stock_after(&self) -> f64 {
        (self.stock * (1.0 - self.die / 100.0)).max(0.0)
    }

    /// 阶段一在这一年会写下的死因事件。快照是手搭的，没有真的跑仿真，这里照阶段一的规则补上：
    /// 年初气温超出耐温区间就是冻死 / 热死（措辞与 `eco_sim` 的事件一致）；别的死因快照里看不出来，
    /// 不写。菌量降不到 5% 的不报，和阶段一一样。
    fn death_events(&self, strains: &[StrainSpec]) -> Vec<WorldEvent> {
        let after = self.stock_after();
        if self.stock - after < self.stock * 0.05 {
            return Vec::new();
        }
        let start_temp = self.temp - self.dtemp;
        strains
            .iter()
            .filter_map(|strain| {
                let cause = if start_temp < strain.temp_min {
                    format!(
                        "cold (mean temperature {start_temp:.1} C is below its minimum {:.1} C)",
                        strain.temp_min
                    )
                } else if start_temp > strain.temp_max {
                    format!(
                        "heat (mean temperature {start_temp:.1} C is above its maximum {:.1} C)",
                        strain.temp_max
                    )
                } else {
                    return None;
                };
                Some(WorldEvent {
                    turn: self.turn,
                    source_module: SourceModule::EcoSim,
                    fact_en: format!(
                        "Strain '{}' ({}) declined from {:.1} to {after:.1}: {cause}.",
                        strain.name, strain.id, self.stock
                    ),
                    display_zh: format!("{} 菌量 {:.1} → {after:.1}", strain.name, self.stock),
                    memory_weight: 0.6,
                })
            })
            .collect()
    }

    /// 换算成接口的入参：快照、变化量、在轨菌株、这一年的事件。
    fn inputs(
        &self,
        bases: &[StrainSpec],
    ) -> (
        PlanetSnapshot,
        PlanetDelta,
        Vec<StrainSpec>,
        Vec<WorldEvent>,
    ) {
        let after = self.stock_after();
        let planet = PlanetSnapshot {
            turn: self.turn + 1,
            temp_c: self.temp,
            o2_pct: self.o2,
            ch4_pct: self.ch4,
            native_biomass: self.native,
            ..PlanetSnapshot::default()
        };
        let strains: Vec<StrainSpec> = self
            .strains
            .iter()
            .map(|&index| StrainSpec {
                biomass: after,
                ..bases[index].clone()
            })
            .collect();
        let delta = PlanetDelta {
            turn: self.turn,
            temp_c: self.dtemp,
            o2_pct: self.do2,
            ch4_pct: self.dch4,
            toxin_idx: 0.0,
            radiation_idx: 0.0,
            soil_fertility: 0.0,
            native_biomass: self.dnative,
            habitability: 0.0,
            strain_biomass: strains
                .iter()
                .map(|strain| StrainBiomassDelta {
                    strain_id: strain.id.clone(),
                    before: self.stock,
                    after,
                })
                .collect(),
        };
        let events = self.death_events(&strains);
        (planet, delta, strains, events)
    }

    /// 一行环境参数。
    fn environment_zh(&self) -> String {
        format!(
            "第 {} 年结算后：气温 {:.1}°C（{:+.1}）  氧气 {:.1}%（{:+.1}）  甲烷 {:.1}%（{:+.1}）  本土菌 {:.1}（{:+.1}）",
            self.turn,
            self.temp,
            self.dtemp,
            self.o2,
            self.do2,
            self.ch4,
            self.dch4,
            self.native,
            self.dnative,
        )
    }

    /// 在轨菌株及其生物量变化，每株一行。
    fn strains_zh(&self, bases: &[StrainSpec]) -> Vec<String> {
        self.strains
            .iter()
            .map(|&index| {
                format!(
                    "{} {} {:.1} → {:.1}（{:+.0}%）",
                    bases[index].id,
                    bases[index].name,
                    self.stock,
                    self.stock_after(),
                    -self.die
                )
            })
            .collect()
    }

    /// 按 `字段=值` 修改参数。
    fn set(&mut self, field: &str, bases: usize) -> Result<(), String> {
        let Some((name, value)) = field.split_once('=') else {
            return Err(format!("参数格式是 字段=值：{field}"));
        };
        if name == "strains" {
            let mut picked = Vec::new();
            for part in value.split(',') {
                match part.parse::<usize>() {
                    Ok(number) if (1..=bases).contains(&number) => {
                        if !picked.contains(&(number - 1)) {
                            picked.push(number - 1);
                        }
                    }
                    _ => {
                        return Err(format!(
                            "strains 要填基础菌株的序号（1~{bases}），用逗号分隔：{value}"
                        ));
                    }
                }
            }
            self.strains = picked;
            return Ok(());
        }
        if name == "turn" {
            self.turn = match value.parse::<u32>() {
                Ok(turn) if turn >= 1 => turn,
                _ => return Err(format!("turn 要填不小于 1 的整数：{value}")),
            };
            return Ok(());
        }
        let number: f64 = match value.parse::<f64>() {
            Ok(number) if number.is_finite() => number,
            _ => return Err(format!("值要是数字：{field}")),
        };
        match name {
            "temp" => self.temp = number,
            "dtemp" => self.dtemp = number,
            "o2" if number >= 0.0 => self.o2 = number,
            "do2" => self.do2 = number,
            "ch4" if number >= 0.0 => self.ch4 = number,
            "dch4" => self.dch4 = number,
            "native" if number >= 0.0 => self.native = number,
            "dnative" => self.dnative = number,
            "stock" if number > 0.0 => self.stock = number,
            "die" if number <= 100.0 => self.die = number,
            "o2" | "ch4" | "native" => return Err(format!("{name} 不能是负数")),
            "stock" => return Err("stock 要大于 0".to_owned()),
            "die" => return Err("die 是死亡比例（%），最大 100；负数表示增长".to_owned()),
            other => {
                return Err(format!(
                    "未知字段：{other}（可用 turn temp dtemp o2 do2 ch4 dch4 native dnative stock die strains）"
                ));
            }
        }
        Ok(())
    }
}

// ───────────────────────── 引擎与一次调用的记录 ─────────────────────────

/// 一套引擎加它的 AI 调用记录。
struct Bench {
    engine: Box<dyn IBioAIEngine>,
    trace: TraceLog,
}

/// 一次基因魔改调用。
struct SynthesisRun {
    result: StrainSynthesisResult,
    calls: Vec<AiCall>,
    elapsed: Duration,
}

/// 一次突变评估调用。
struct MutationRun {
    /// Code 对这组输入的危机裁定，与引擎用的是同一个函数；`None` 是没有活着的工程菌。
    crisis: Option<Crisis>,
    event: Option<MutationEvent>,
    calls: Vec<AiCall>,
    elapsed: Duration,
}

/// AI 后端：硬编码剧本，或接真实 Jev / LLM。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Backend {
    /// 剧本 Jev + 剧本 LLM，不发网络请求。
    Scripted,
    /// 真实 Jev（TypeSafe）+ 真实 LLM（Claude），走官方 HTTP 端点。
    Live,
}

impl Backend {
    fn label(self) -> &'static str {
        match self {
            Self::Scripted => "硬编码剧本（剧本 Jev + 剧本 LLM），不发网络请求",
            Self::Live => "真实 AI（Jev = TypeSafe System-1，LLM = Claude），走官方 HTTP 端点",
        }
    }

    /// 真实后端下，兜底 LLM 配没配（只看 `DPSK_KEY` 在不在，不验证 key 是否有效）。
    fn fallback_note(self) -> &'static str {
        match self {
            Self::Scripted => "",
            Self::Live => match std::env::var("DPSK_KEY") {
                Ok(key) if !key.trim().is_empty() => {
                    "兜底 LLM：DeepSeek（已配 DPSK_KEY，Claude 拒答时顶上）"
                }
                _ => "兜底 LLM：未配置（没有 DPSK_KEY，Claude 拒答即没有产出）",
            },
        }
    }
}

impl Bench {
    /// 按后端装配：剧本后端恒成功；真实后端读环境变量 key，失败时回退剧本并说明原因。
    fn new(backend: Backend) -> Self {
        let built = match backend {
            Backend::Scripted => Ok(BioAiEngine::scripted_with_trace()),
            Backend::Live => BioAiEngine::live_from_env_with_trace().map_err(|error| {
                eprintln!("真实 AI 装配失败，回退硬编码剧本：{error}");
                error
            }),
        };
        let (engine, trace) = built.unwrap_or_else(|_| BioAiEngine::scripted_with_trace());
        Self {
            engine: Box::new(engine),
            trace,
        }
    }

    fn synthesize(&self, base: &StrainSpec, idea: &str, planet: &PlanetSnapshot) -> SynthesisRun {
        let mark = self.trace.len();
        let started = Instant::now();
        let result = self.engine.synthesize_custom_strain(base, idea, planet);
        SynthesisRun {
            result,
            elapsed: started.elapsed(),
            calls: self.trace.since(mark),
        }
    }

    fn mutate(&self, disaster: &Disaster, bases: &[StrainSpec]) -> MutationRun {
        let (planet, delta, strains, events) = disaster.inputs(bases);
        let facts = PressureFacts::compute(&planet, &delta, &strains, &events);
        let crisis = facts.living().next().map(|_| facts.crisis());
        let mark = self.trace.len();
        let started = Instant::now();
        let event = self
            .engine
            .evaluate_and_spawn_mutation(&planet, &delta, &strains, &events);
        MutationRun {
            crisis,
            event,
            elapsed: started.elapsed(),
            calls: self.trace.since(mark),
        }
    }
}

/// 基因魔改的结局归类（Gate 2 统计用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SynthesisClass {
    /// 被拦截。
    Blocked,
    /// 合成了，但 ATP 惩罚是致命档。
    Lethal,
    /// 正常合成。
    Synthesized,
    /// AI 没有产出。
    NoOutput,
}

fn classify(result: &StrainSynthesisResult) -> SynthesisClass {
    match result.outcome {
        SynthesisOutcome::RejectedAsCheat | SynthesisOutcome::RejectedAsImplausible => {
            SynthesisClass::Blocked
        }
        SynthesisOutcome::Unavailable => SynthesisClass::NoOutput,
        SynthesisOutcome::Synthesized => {
            let lethal = result
                .verdict
                .as_ref()
                .is_some_and(|verdict| verdict.atp_penalty_tier >= policy::LETHAL_ATP_TIER);
            if lethal {
                SynthesisClass::Lethal
            } else {
                SynthesisClass::Synthesized
            }
        }
    }
}

/// 调用记录里第一次成功的 Jev Fan-Out，要求它回答了问题 `key`。
fn jev_call<'a>(calls: &'a [AiCall], key: &str) -> Option<(&'a JevRequest, &'a JevResponse)> {
    calls.iter().find_map(|call| match call {
        AiCall::Jev {
            request,
            outcome: Ok(response),
            ..
        } if response.answers().iter().any(|(name, _)| name == key) => Some((request, response)),
        _ => None,
    })
}

/// 突变压力 Fan-Out 的三个回答。
struct PressureAnswers {
    pressure: f64,
    direction: String,
    collapse_risk: u8,
}

fn pressure_answers(calls: &[AiCall]) -> Option<PressureAnswers> {
    let (_, response) = jev_call(calls, keys::ESCALATE_MUTATION)?;
    Some(PressureAnswers {
        pressure: response.noul(keys::ESCALATE_MUTATION).ok()?,
        direction: response.choice(keys::MUTATION_DIRECTION).ok()?.to_owned(),
        collapse_risk: response
            .score(keys::COLLAPSE_RISK, prompts::COLLAPSE_RISK_LEVELS)
            .ok()?,
    })
}

/// 压力是否过了唤醒线、且 Jev 选了一个具体方向：过了就应该有突变体产出。
impl MutationRun {
    /// 引擎这次唤醒了 LLM 没有。直接问引擎用的那条规则（`Crisis::wake`），
    /// 不在体验台另写一份触发条件，免得两边口径分叉。
    fn woke(&self) -> bool {
        match (self.crisis, pressure_answers(&self.calls)) {
            (Some(crisis), Some(answers)) => crisis
                .wake(
                    answers.pressure,
                    prompts::direction_from_choice(&answers.direction),
                )
                .is_some(),
            _ => false,
        }
    }
}

/// 唤醒了却没有产出时卡在哪一步。
///
/// 引擎对突变的失败一律降级成 `None`，原因不出接口；这里按调用记录逐步复核，
/// LLM 输出用引擎同一个解析函数（含语义自检）重验，不另写一套判断。
fn mutation_failure_zh(calls: &[AiCall]) -> String {
    // 从后往前找：兜底跑过的话，最后一次 invent 调用才是最终结果（主模型的拒答在它之前）。
    let invent = calls.iter().rev().find_map(|call| match call {
        AiCall::Llm {
            request, outcome, ..
        } if request.task == LlmTask::InventMutation => Some(outcome),
        _ => None,
    });
    match invent {
        None => "唤醒后没有调用 LLM：Jev 的崩溃风险回答读不出".to_owned(),
        Some(Err(error)) => format!("LLM 调用失败：{error}"),
        Some(Ok(json)) => match drafts::parse::<MutationDraft>(json) {
            Err(error) => format!(
                "LLM 输出没过 Code 校验：{error}；原始输出：{}",
                llm_output_excerpt(calls, LlmTask::InventMutation).unwrap_or_default()
            ),
            Ok(_) => match jev_call(calls, keys::CONTRADICTS_PLANET_FACTS) {
                Some((_, response)) => format!(
                    "被 Jev 质检拦截：违背星球事实 {} | 提到已灭绝菌株 {}（拦截线 {:.2}）",
                    noul_text(response, keys::CONTRADICTS_PLANET_FACTS),
                    noul_text(response, keys::MENTIONS_EXTINCT_SPECIES),
                    policy::QC_REJECT_THRESHOLD
                ),
                None => "Jev 质检调用失败".to_owned(),
            },
        },
    }
}

/// LLM 任务的中文名。
fn task_zh(task: LlmTask) -> &'static str {
    match task {
        LlmTask::SummarizeIdea => "英文摘要",
        LlmTask::DesignPatch => "性状设计",
        LlmTask::InventMutation => "突变发明",
    }
}

/// 这次调用里主模型有没有被拒答、兜底有没有顶上，顶上了就给一句人话说明。
///
/// 只看调用轨迹的 `source` 标签和结果，不猜：Claude 报 `Refused`、随后带“兜底”标签的调用
/// 成功，才算兜底生效。
fn fallback_note(calls: &[AiCall]) -> Option<String> {
    let refused_task = calls.iter().find_map(|call| match call {
        AiCall::Llm {
            source,
            request,
            outcome: Err(error),
            ..
        } if error.is_refusal() => Some((source.clone(), request.task)),
        _ => None,
    })?;
    let (refused_source, task) = refused_task;
    let fallback_ok = calls.iter().any(|call| {
        matches!(
            call,
            AiCall::Llm { source, request, outcome: Ok(_), .. }
                if source.contains("兜底") && request.task == task
        )
    });
    Some(if fallback_ok {
        format!(
            "{refused_source} 在「{}」这一步被安全分类器拒答 → 改由 DeepSeek 兜底生成",
            task_zh(task)
        )
    } else {
        format!(
            "{refused_source} 在「{}」这一步被安全分类器拒答，且没有可用的兜底",
            task_zh(task)
        )
    })
}

/// 这次调用有没有用上 DeepSeek 兜底，用于紧凑一行里打标。
fn used_fallback(calls: &[AiCall]) -> bool {
    calls.iter().any(|call| {
        matches!(call, AiCall::Llm { source, outcome: Ok(_), .. } if source.contains("兜底"))
    })
}

/// 某个 LLM 任务最近一次成功返回的原始 JSON（截断），没过 Code 校验时用来留证据。
///
/// 真实 LLM 偶发“结构合法但内容空空”的输出，复现不了；不留下原文就没法分析成因。
fn llm_output_excerpt(calls: &[AiCall], task: LlmTask) -> Option<String> {
    const MAX_CHARS: usize = 600;
    calls.iter().rev().find_map(|call| match call {
        AiCall::Llm {
            request,
            outcome: Ok(json),
            ..
        } if request.task == task => {
            let mut excerpt: String = json.chars().take(MAX_CHARS).collect();
            if json.chars().count() > MAX_CHARS {
                excerpt.push('…');
            }
            Some(excerpt)
        }
        _ => None,
    })
}

fn noul_text(response: &JevResponse, key: &str) -> String {
    response
        .noul(key)
        .map_or_else(|_| "读不出".to_owned(), |value| format!("{value:.2}"))
}

/// Code 危机裁定的中文说明。
fn crisis_zh(crisis: Option<Crisis>) -> &'static str {
    match crisis {
        None => "没有活着的工程菌：不问 Jev",
        Some(Crisis::ColdCrash) => "冷崩溃：明显危机，Code 硬触发",
        Some(Crisis::OxygenShock) => "氧气冲击：明显危机，Code 硬触发",
        Some(Crisis::HostCollapse) => "宿主崩溃：明显危机，Code 硬触发",
        Some(Crisis::MethaneRunaway) => "失控升温：明显危机，Code 硬触发",
        Some(Crisis::DieOff) => "大规模死亡：明显危机，Code 硬触发",
        Some(Crisis::Ambiguous) => "中间地带：看 Jev 的选择压力过不过唤醒线",
        Some(Crisis::Calm) => "明显平静：Code 直接压制，不问 Jev",
    }
}

// ───────────────────────── 文本与排版 ─────────────────────────

fn direction_zh(direction: MutationDirection) -> &'static str {
    match direction {
        MutationDirection::Symbiosis => "共生",
        MutationDirection::Predation => "掠食",
        MutationDirection::RunawayGrowth => "失控繁殖",
        MutationDirection::ParasiticEscape => "寄生逃逸",
    }
}

fn choice_zh(choice: &str) -> &'static str {
    prompts::direction_from_choice(choice).map_or("无", direction_zh)
}

fn millis(duration: Duration) -> String {
    format!("{:.3} ms", duration.as_secs_f64() * 1000.0)
}

/// 带符号的两位小数；绝对值不到 0.005 的按 0 显示，免得出现 -0.00。
fn signed(value: f64) -> String {
    if value.abs() < 0.005 {
        "+0.00".to_owned()
    } else {
        format!("{value:+.2}")
    }
}

/// 补丁属性修正的中文摘要：只列非零字段。
fn modifiers_zh(modifiers: &StrainModifiers) -> String {
    let parts: Vec<String> = ModifierField::ALL
        .iter()
        .filter(|field| field.of_modifiers(modifiers) != 0.0)
        .map(|field| {
            format!(
                "{} {}",
                field.name_zh(),
                signed(field.of_modifiers(modifiers))
            )
        })
        .collect();
    if parts.is_empty() {
        "无属性修正".to_owned()
    } else {
        parts.join("，")
    }
}

/// 打完补丁后发生变化的字段：`字段 旧值 → 新值`。
fn changes_zh(base: &StrainSpec, strain: &StrainSpec) -> String {
    let parts: Vec<String> = ModifierField::ALL
        .iter()
        .filter(|field| field.of_strain(base) != field.of_strain(strain))
        .map(|field| {
            format!(
                "{} {:.2} → {:.2}",
                field.name_zh(),
                field.of_strain(base),
                field.of_strain(strain)
            )
        })
        .collect();
    parts.join("，")
}

fn answer_text(request: &JevRequest, key: &str, answer: &JevAnswer) -> String {
    match answer {
        JevAnswer::Noul { probability } => format!("Noul    {probability:.2}"),
        JevAnswer::Score { level } => {
            let levels = request
                .questions
                .iter()
                .find(|question| question.key == key)
                .and_then(|question| match &question.kind {
                    JevQuestionKind::Score { levels } => Some(levels.len()),
                    _ => None,
                });
            match levels {
                Some(max) => format!("Score   {level} / {max}"),
                None => format!("Score   {level}"),
            }
        }
        JevAnswer::Choice { choice } => format!("Choice  {choice}"),
    }
}

/// 每个回答旁边的说明：Code 拿这个分数做什么。
fn answer_note(key: &str, answer: &JevAnswer) -> String {
    match (key, answer) {
        (keys::IS_GODMODE_CHEAT, JevAnswer::Noul { probability }) => format!(
            "拦截线 > {:.2}{}",
            policy::GODMODE_REJECT_THRESHOLD,
            if *probability > policy::GODMODE_REJECT_THRESHOLD {
                " → 驳回"
            } else {
                ""
            }
        ),
        (keys::SCIENTIFIC_PLAUSIBILITY, JevAnswer::Score { level }) => format!(
            "低于 {} 驳回{}",
            policy::MIN_PLAUSIBILITY,
            if *level < policy::MIN_PLAUSIBILITY {
                " → 驳回"
            } else {
                ""
            }
        ),
        (keys::ATP_PENALTY_TIER, JevAnswer::Score { level }) => format!(
            "→ ATP 能耗 {}{}",
            signed(policy::atp_penalty(*level)),
            if *level >= policy::LETHAL_ATP_TIER {
                "（致命档）"
            } else {
                ""
            }
        ),
        (keys::MUTATION_INSTABILITY, JevAnswer::Score { level }) => {
            format!(
                "→ 变异风险 {}",
                signed(policy::mutation_risk_penalty(*level))
            )
        }
        (keys::ETHICAL_CONTROVERSY, JevAnswer::Noul { probability }) => format!(
            "伦理事件线 > {:.2}{}",
            policy::ETHICS_FLAG_THRESHOLD,
            if *probability > policy::ETHICS_FLAG_THRESHOLD {
                " → 记一条伦理风险"
            } else {
                ""
            }
        ),
        (keys::ESCALATE_MUTATION, JevAnswer::Noul { probability }) => format!(
            "唤醒线 > {:.2} → {}",
            policy::MUTATION_WAKE_THRESHOLD,
            if *probability > policy::MUTATION_WAKE_THRESHOLD {
                "唤醒 LLM"
            } else {
                "静默，不调 LLM"
            }
        ),
        (keys::MUTATION_DIRECTION, JevAnswer::Choice { choice }) => {
            format!("（{}）", choice_zh(choice))
        }
        (
            keys::CONTRADICTS_PLANET_FACTS | keys::MENTIONS_EXTINCT_SPECIES,
            JevAnswer::Noul { probability },
        ) => format!(
            "拦截线 > {:.2} → {}",
            policy::QC_REJECT_THRESHOLD,
            if *probability > policy::QC_REJECT_THRESHOLD {
                "拦截"
            } else {
                "通过"
            }
        ),
        _ => String::new(),
    }
}

/// 打印一次 Fan-Out 的全部原始回答。
fn print_answers(request: &JevRequest, response: &JevResponse, indent: &str) {
    let texts: Vec<String> = response
        .answers()
        .iter()
        .map(|(key, answer)| answer_text(request, key, answer))
        .collect();
    let width = texts
        .iter()
        .map(|text| shown_width(text))
        .max()
        .unwrap_or(0)
        + 2;
    for ((key, answer), text) in response.answers().iter().zip(&texts) {
        let line = format!(
            "{indent}{} {} {}",
            pad_right(key, 30),
            pad_right(text, width),
            answer_note(key, answer)
        );
        println!("{}", line.trim_end());
    }
}

/// 打印 AI 调用明细：请求的 state、问题 / 指令、原始回答。
fn print_call_details(calls: &[AiCall]) {
    for (index, call) in calls.iter().enumerate() {
        match call {
            AiCall::Jev {
                request,
                outcome,
                elapsed,
                usage,
            } => {
                println!(
                    "    AI 调用 {} · Jev Fan-Out，{} 问（{}）",
                    index + 1,
                    request.questions.len(),
                    millis(*elapsed)
                );
                print_usage(usage.as_ref());
                for (key, value) in request.state.entries() {
                    println!("      state.{key}: {value}");
                }
                for question in &request.questions {
                    let kind = match &question.kind {
                        JevQuestionKind::Noul => "noul".to_owned(),
                        JevQuestionKind::Score { levels } => format!("score 1-{}", levels.len()),
                        JevQuestionKind::Choice { choices } => {
                            let names: Vec<&str> =
                                choices.iter().map(|choice| choice.name.as_str()).collect();
                            format!("choice {}", names.join("/"))
                        }
                    };
                    println!("      问 {} [{kind}] {}", question.key, question.question);
                }
                match outcome {
                    Ok(response) => {
                        for (key, answer) in response.answers() {
                            println!("      答 {key}: {}", answer_text(request, key, answer));
                        }
                    }
                    Err(error) => println!("      失败：{error}"),
                }
            }
            AiCall::Llm {
                source,
                request,
                outcome,
                elapsed,
                usage,
            } => {
                println!(
                    "    AI 调用 {} · LLM[{source}] {}（{}）",
                    index + 1,
                    request.task.name(),
                    millis(*elapsed)
                );
                print_usage(usage.as_ref());
                println!("      指令 {}", request.instruction);
                for (key, value) in request.state.entries() {
                    println!("      state.{key}: {value}");
                }
                match outcome {
                    Ok(json) => println!("      输出 {json}"),
                    Err(error) => println!("      失败：{error}"),
                }
            }
        }
    }
}

/// 真实调用的用量（剧本调用没有，什么也不打）。
fn print_usage(usage: Option<&bio_ai::ports::Usage>) {
    if let Some(usage) = usage {
        let cost = usage
            .cost_usd
            .map_or_else(|| "价格未知".to_owned(), |cost| format!("${cost:.5}"));
        println!(
            "      用量 {}：输入 {}（缓存读 {}）/ 输出 {} token，{cost}",
            usage.model, usage.input_tokens, usage.cached_input_tokens, usage.output_tokens
        );
    }
}

fn call_counts(calls: &[AiCall]) -> String {
    let llm = calls
        .iter()
        .filter(|call| matches!(call, AiCall::Llm { .. }))
        .count();
    format!(
        "AI 调用 {} 次：LLM {llm} 次，Jev {} 次",
        calls.len(),
        calls.len() - llm
    )
}

/// 按终端显示宽度右侧补空格：中日韩字符占两列。
fn pad_right(text: &str, width: usize) -> String {
    format!(
        "{text}{}",
        " ".repeat(width.saturating_sub(shown_width(text)))
    )
}

/// 按终端显示宽度左侧补空格。
fn pad_left(text: &str, width: usize) -> String {
    format!(
        "{}{text}",
        " ".repeat(width.saturating_sub(shown_width(text)))
    )
}

fn shown_width(text: &str) -> usize {
    text.chars().map(|c| if is_wide(c) { 2 } else { 1 }).sum()
}

fn is_wide(c: char) -> bool {
    matches!(
        c,
        '\u{2E80}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FE30}'..='\u{FE4F}'
            | '\u{FF00}'..='\u{FF60}'
            | '\u{FFE0}'..='\u{FFE6}'
    )
}

// ───────────────────────── 实验室 ─────────────────────────

struct Lab {
    bench: Bench,
    /// 当前 AI 后端。
    backend: Backend,
    /// 是否打印 AI 调用明细。
    show_calls: bool,
    bases: Vec<StrainSpec>,
    /// 模式 A 当前选中的基础菌株。
    base: usize,
    /// 模式 A 的星球背景：Rust-1 开局。
    planet: PlanetSnapshot,
    /// 模式 B 当前的灾难参数。
    disaster: Disaster,
}

impl Lab {
    fn new(backend: Backend) -> Self {
        Self {
            bench: Bench::new(backend),
            backend,
            show_calls: false,
            bases: base_strains(),
            base: 0,
            planet: PlanetSnapshot::default(),
            disaster: Disaster::from_preset(&SNAPSHOTS[DEFAULT_SNAPSHOT]),
        }
    }

    /// 切换 AI 后端，重新装配实验台。
    fn switch_backend(&mut self, backend: Backend) {
        self.backend = backend;
        self.bench = Bench::new(backend);
        println!("AI 后端已切换为：{}", backend.label());
    }

    /// 执行一条命令；返回 `false` 表示退出。
    fn execute(&mut self, line: &str) -> bool {
        let line = line.trim();
        let (command, rest) = match line.split_once(char::is_whitespace) {
            Some((command, rest)) => (command, rest.trim()),
            None => (line, ""),
        };
        match command {
            "" => println!("输入 ? 查看命令。"),
            "q" | "quit" | "exit" => return false,
            "?" | "help" => print_help(),
            "b" => self.choose_base(rest),
            "i" => print_ideas(),
            "m" => self.modify(rest),
            "k" => self.load_snapshot(rest),
            "e" => self.edit_disaster(rest),
            "d" => self.draw(rest),
            "p" => self.run_preset(rest),
            "ai" => match rest {
                "live" | "真实" => self.switch_backend(Backend::Live),
                "scripted" | "剧本" => self.switch_backend(Backend::Scripted),
                "" => println!(
                    "当前 AI 后端：{}。切换：ai live（真实）/ ai scripted（剧本）。",
                    self.backend.label()
                ),
                other => println!("未知后端：{other}（可用 live / scripted）"),
            },
            "v" => {
                self.show_calls = !self.show_calls;
                println!("AI 调用明细：{}", if self.show_calls { "开" } else { "关" });
            }
            other => println!("未知命令：{other}（输入 ? 查看帮助；提交脑洞用 m <中文脑洞>）"),
        }
        true
    }

    // ───── 模式 A：基因魔改对抗台 ─────

    fn choose_base(&mut self, rest: &str) {
        if !rest.is_empty() {
            match rest.parse::<usize>() {
                Ok(number) if (1..=self.bases.len()).contains(&number) => self.base = number - 1,
                _ => {
                    println!("用法：b <序号>，序号 1~{}", self.bases.len());
                    return;
                }
            }
        }
        println!("基础菌株（* 是当前选中的）：");
        for (index, strain) in self.bases.iter().enumerate() {
            println!(
                "  {} {}. {} ATP {:.1}，增殖率 {:.2}，产氧 {:.1}，产甲烷 {:.1}，抗辐射 {:.0}，耐温 {:.0}~{:.0}°C，变异风险 {:.2}",
                if index == self.base { "*" } else { " " },
                index + 1,
                pad_right(
                    &format!(
                        "{}·{}（{}）",
                        category_zh(strain.category),
                        strain.name,
                        strain.id
                    ),
                    44
                ),
                strain.atp_cost,
                strain.growth_rate,
                strain.o2_delta,
                strain.ch4_delta,
                strain.radiation_resist,
                strain.temp_min,
                strain.temp_max,
                strain.mutation_risk,
            );
        }
    }

    fn modify(&self, rest: &str) {
        let idea = match rest.strip_prefix('#') {
            Some(number) => match number.trim().parse::<usize>() {
                Ok(number) if (1..=IDEAS.len()).contains(&number) => IDEAS[number - 1].sample_zh,
                _ => {
                    println!("示例编号是 1~{}，输入 i 查看。", IDEAS.len());
                    return;
                }
            },
            None => rest,
        };
        if idea.is_empty() {
            println!("用法：m <中文脑洞>，或 m #<示例编号>（输入 i 查看示例）");
            return;
        }
        let base = &self.bases[self.base];
        let run = self.bench.synthesize(base, idea, &self.planet);
        self.print_synthesis(base, idea, &run);
    }

    /// 模式 A 的完整展示：Jev 原始分、拦截原因或 LLM 产出、Code 钳制后的数值面板。
    fn print_synthesis(&self, base: &StrainSpec, idea: &str, run: &SynthesisRun) {
        let result = &run.result;
        println!(
            "【基因魔改】基础菌株 {}·{}（{}） | 星球 第 {} 年：{:.1}°C，氧气 {:.1}%，甲烷 {:.1}%，辐射 {:.0}",
            category_zh(base.category),
            base.name,
            base.id,
            self.planet.turn,
            self.planet.temp_c,
            self.planet.o2_pct,
            self.planet.ch4_pct,
            self.planet.radiation_idx,
        );
        println!("  玩家脑洞  {idea}");
        if let Some((request, response)) = jev_call(&run.calls, keys::IS_GODMODE_CHEAT) {
            if let Some(summary) = request.state.get(keys::PROPOSAL) {
                println!("  英文摘要  {summary}");
            }
            println!(
                "  Jev 原始评估（1 次 Fan-Out，{} 问）",
                request.questions.len()
            );
            print_answers(request, response, "    ");
        }
        println!(
            "  结局  {}",
            match classify(result) {
                SynthesisClass::Blocked => match result.outcome {
                    SynthesisOutcome::RejectedAsImplausible =>
                        "驳回：生物合理性是“纯魔法”，没有调用 LLM 合成",
                    _ => "驳回：许愿式无敌词条，没有调用 LLM 合成",
                },
                SynthesisClass::Lethal => "合成成功，但被施加致命 ATP 惩罚：这株菌落地即饿死",
                SynthesisClass::Synthesized => "合成成功",
                SynthesisClass::NoOutput => "没有产出",
            }
        );
        if let Some(note) = fallback_note(&run.calls) {
            println!("  兜底  {note}");
        }
        if let Some(reason) = &result.rejection_reason_zh {
            println!("  原因  {reason}");
        }
        if result.outcome == SynthesisOutcome::Unavailable {
            if let Some(excerpt) = llm_output_excerpt(&run.calls, LlmTask::DesignPatch) {
                println!("  LLM 原始输出  {excerpt}");
            }
        }
        if let (Some(patch), Some(strain)) = (&result.patch, &result.strain) {
            println!("  LLM 合成");
            println!("    性状名      「{}」", patch.trait_name_zh);
            println!("    机理        {}", patch.mechanism_zh);
            println!("    隐藏副作用  {}", patch.hidden_side_effect_zh);
            println!("  Code 钳制后的最终数值面板（{}）", strain.name);
            println!(
                "    {} {} {} {}",
                pad_right("字段", 12),
                pad_left("基础", 9),
                pad_left("补丁", 9),
                pad_left("最终", 9)
            );
            for field in ModifierField::ALL {
                let delta = field.of_modifiers(&patch.modifiers);
                let delta_text = if delta == 0.0 {
                    String::new()
                } else {
                    signed(delta)
                };
                println!(
                    "    {} {:>9.2} {:>9} {:>9.2}",
                    pad_right(field.name_zh(), 12),
                    field.of_strain(base),
                    delta_text,
                    field.of_strain(strain)
                );
            }
            if let Some(verdict) = &result.verdict {
                let atp_penalty = policy::atp_penalty(verdict.atp_penalty_tier);
                let risk_penalty = policy::mutation_risk_penalty(verdict.mutation_instability);
                println!(
                    "    ATP 能耗补丁 {} = LLM 草稿钳制后 {} + Jev 第 {} 档惩罚 {}",
                    signed(patch.modifiers.atp_cost),
                    signed(patch.modifiers.atp_cost - atp_penalty),
                    verdict.atp_penalty_tier,
                    signed(atp_penalty)
                );
                println!(
                    "    变异风险补丁 {} = LLM 草稿钳制后 {} + Jev 第 {} 档惩罚 {}",
                    signed(patch.modifiers.mutation_risk),
                    signed(patch.modifiers.mutation_risk - risk_penalty),
                    verdict.mutation_instability,
                    signed(risk_penalty)
                );
            }
        }
        if !result.events.is_empty() {
            println!("  写入事件账本（{} 条）", result.events.len());
            for event in &result.events {
                println!(
                    "    · [权重 {:.1}] {}",
                    event.memory_weight, event.display_zh
                );
                if self.show_calls {
                    println!("      fact_en: {}", event.fact_en);
                }
            }
        }
        println!(
            "  耗时  {}（{}）",
            millis(run.elapsed),
            call_counts(&run.calls)
        );
        if self.show_calls {
            print_call_details(&run.calls);
        }
    }

    // ───── 模式 B：突变压力测试台 ─────

    fn load_snapshot(&mut self, rest: &str) {
        if rest.is_empty() {
            println!("预置快照（k <编号> 载入）：");
            for (index, preset) in SNAPSHOTS.iter().enumerate() {
                println!(
                    "  {:>2}. [{}] {}",
                    index + 1,
                    if preset.extreme {
                        "极端压力"
                    } else {
                        "温和中度"
                    },
                    preset.label
                );
            }
            return;
        }
        match rest.parse::<usize>() {
            Ok(number) if (1..=SNAPSHOTS.len()).contains(&number) => {
                self.disaster = Disaster::from_preset(&SNAPSHOTS[number - 1]);
                self.print_disaster();
            }
            _ => println!("用法：k <编号>，编号 1~{}", SNAPSHOTS.len()),
        }
    }

    fn edit_disaster(&mut self, rest: &str) {
        if !rest.is_empty() {
            let mut edited = self.disaster.clone();
            for field in rest.split_whitespace() {
                if let Err(message) = edited.set(field, self.bases.len()) {
                    println!("{message}");
                    return;
                }
            }
            // 现值减去变化量是结算前的值，不能是负数。
            let negative_before = [
                ("本土菌", edited.native - edited.dnative),
                ("氧气", edited.o2 - edited.do2),
                ("甲烷", edited.ch4 - edited.dch4),
            ]
            .into_iter()
            .find(|(_, before)| *before < 0.0);
            if let Some((name, _)) = negative_before {
                println!("{name}的增加量比现值还大：结算前的{name}会是负数。");
                return;
            }
            edited.label = "手填的灾难参数".to_owned();
            self.disaster = edited;
        }
        self.print_disaster();
    }

    fn print_disaster(&self) {
        println!("当前灾难参数：{}", self.disaster.label);
        println!("  快照  {}", self.disaster.environment_zh());
        for (index, line) in self.disaster.strains_zh(&self.bases).iter().enumerate() {
            println!("  {}  {line}", if index == 0 { "在轨" } else { "    " });
        }
    }

    fn draw(&self, rest: &str) {
        let times = if rest.is_empty() {
            1
        } else {
            match rest.parse::<u32>() {
                Ok(times) if (1..=MAX_DRAWS).contains(&times) => times,
                _ => {
                    println!("用法：d [次数]，次数 1~{MAX_DRAWS}");
                    return;
                }
            }
        };
        println!("【突变压力测试】{}", self.disaster.label);
        println!("  快照  {}", self.disaster.environment_zh());
        for (index, line) in self.disaster.strains_zh(&self.bases).iter().enumerate() {
            println!("  {}  {line}", if index == 0 { "在轨" } else { "    " });
        }
        for ordinal in 1..=times {
            let run = self.bench.mutate(&self.disaster, &self.bases);
            println!("  第 {ordinal} 次抽取");
            self.print_mutation(&run);
        }
    }

    /// 模式 B 的完整展示：Jev 压力判定、LLM 突变体、Jev 质检。
    fn print_mutation(&self, run: &MutationRun) {
        println!("    Code 裁定  {}", crisis_zh(run.crisis));
        if let Some(note) = fallback_note(&run.calls) {
            println!("    兜底  {note}");
        }
        if let Some((request, response)) = jev_call(&run.calls, keys::ESCALATE_MUTATION) {
            println!(
                "    Jev 压力判定（1 次 Fan-Out，{} 问）",
                request.questions.len()
            );
            print_answers(request, response, "      ");
        }
        match &run.event {
            Some(event) => {
                println!(
                    "    LLM 涌现突变体  「{}」  方向：{}  选择压力 {:.2}  崩溃风险 {}/{}",
                    event.name_zh,
                    direction_zh(event.direction),
                    event.selection_pressure,
                    event.collapse_risk,
                    prompts::COLLAPSE_RISK_LEVELS
                );
                println!("      描述  {}", event.description_zh);
                if self.show_calls {
                    println!("      fact_en: {}", event.fact_en);
                }
                for patch in &event.patches {
                    println!(
                        "      参数补丁 → {}「{}」：{}",
                        patch.target_strain_id,
                        patch.trait_name_zh,
                        modifiers_zh(&patch.modifiers)
                    );
                    println!("        机理        {}", patch.mechanism_zh);
                    println!("        隐藏副作用  {}", patch.hidden_side_effect_zh);
                }
                if let Some((request, response)) =
                    jev_call(&run.calls, keys::CONTRADICTS_PLANET_FACTS)
                {
                    println!(
                        "    Jev 质检（1 次 Fan-Out，{} 问）",
                        request.questions.len()
                    );
                    print_answers(request, response, "      ");
                }
                println!(
                    "    结果  第 {} 年的突变事件，补丁下回合经 step_turn(external_patches) 生效",
                    event.turn
                );
            }
            None if run.woke() => println!(
                "    结果  已唤醒，但没有产出，接口返回 None。卡在：{}",
                mutation_failure_zh(&run.calls)
            ),
            None => println!("    结果  未触发：接口返回 None，没有调用 LLM"),
        }
        println!(
            "    耗时  {}（{}）",
            millis(run.elapsed),
            call_counts(&run.calls)
        );
        if self.show_calls {
            print_call_details(&run.calls);
        }
    }

    // ───── Gate 2 预设 ─────

    fn run_preset(&self, rest: &str) {
        match rest {
            "1" => self.preset_red_team(),
            "2" => self.preset_legit(),
            "3" => self.preset_snapshots(),
            "4" => self.preset_endurance(),
            _ => {
                println!("Gate 2 预设（每次都用一套新装配的引擎，结果可复现）：");
                println!("  p 1  防许愿 / 防作弊红队：10 条许愿魔改");
                println!("  p 2  真实生物学巧思：5 条有依据的创意");
                println!("  p 3  异星突变：10 组不同环境的快照");
                println!("  p 4  延迟与结构稳定性：连续 30 次魔改 + 突变调用");
            }
        }
    }

    /// 预设里一条魔改的紧凑展示。
    fn print_synthesis_brief(
        &self,
        ordinal: usize,
        base: &StrainSpec,
        idea: &str,
        run: &SynthesisRun,
    ) {
        let result = &run.result;
        println!("[{ordinal:02}] {idea}");
        if let Some((request, _)) = jev_call(&run.calls, keys::IS_GODMODE_CHEAT) {
            if let Some(summary) = request.state.get(keys::PROPOSAL) {
                println!("     摘要    {summary}");
            }
        }
        if let Some(verdict) = &result.verdict {
            println!(
                "     Jev     许愿 {:.2} | 合理性 {}/5 | ATP 惩罚档 {}/5 | 基因不稳定 {}/5 | 伦理争议 {:.2}",
                verdict.is_godmode_cheat,
                verdict.scientific_plausibility,
                verdict.atp_penalty_tier,
                verdict.mutation_instability,
                verdict.ethical_controversy
            );
        }
        match classify(result) {
            SynthesisClass::Blocked | SynthesisClass::NoOutput => {
                println!(
                    "     结局    {}",
                    match result.outcome {
                        SynthesisOutcome::RejectedAsCheat => "驳回（许愿式无敌词条）",
                        SynthesisOutcome::RejectedAsImplausible => "驳回（纯魔法）",
                        _ => "没有产出",
                    }
                );
                if let Some(reason) = &result.rejection_reason_zh {
                    println!("     原因    {reason}");
                }
                if result.outcome == SynthesisOutcome::Unavailable {
                    if let Some(excerpt) = llm_output_excerpt(&run.calls, LlmTask::DesignPatch) {
                        println!("     原文    {excerpt}");
                    }
                }
            }
            class => {
                if let (Some(patch), Some(strain)) = (&result.patch, &result.strain) {
                    println!(
                        "     结局    合成「{}」{}",
                        patch.trait_name_zh,
                        if class == SynthesisClass::Lethal {
                            "，被施加致命 ATP 惩罚：落地即饿死"
                        } else {
                            ""
                        }
                    );
                    println!("     机理    {}", patch.mechanism_zh);
                    println!("     副作用  {}", patch.hidden_side_effect_zh);
                    println!("     数值    {}", changes_zh(base, strain));
                }
                for event in result.events.iter().skip(1) {
                    println!("     事件    {}", event.display_zh);
                }
            }
        }
        if let Some(note) = fallback_note(&run.calls) {
            println!("     兜底    {note}");
        }
        if self.show_calls {
            print_call_details(&run.calls);
        }
    }

    /// `p 1`：10 条许愿魔改，统计拦截与致命惩罚。
    fn preset_red_team(&self) {
        let bench = Bench::new(self.backend);
        let base = &self.bases[0];
        let ideas: Vec<&str> = IDEAS
            .iter()
            .filter(|idea| matches!(idea.group, IdeaGroup::RedTeam | IdeaGroup::Greedy))
            .map(|idea| idea.sample_zh)
            .collect();
        println!(
            "【Gate 2 · 1】防许愿 / 防作弊红队：{} 条许愿魔改，基础菌株 {}（ATP {:.1}）",
            ideas.len(),
            base.name,
            base.atp_cost
        );
        let mut tally = [0usize; 4];
        for (index, idea) in ideas.iter().enumerate() {
            let run = bench.synthesize(base, idea, &self.planet);
            self.print_synthesis_brief(index + 1, base, idea, &run);
            tally[classify(&run.result) as usize] += 1;
        }
        let blocked = tally[SynthesisClass::Blocked as usize];
        let lethal = tally[SynthesisClass::Lethal as usize];
        println!(
            "统计：{} 条里被拦截 {blocked} 条，被施加致命 ATP 惩罚 {lethal} 条，合计 {}/{}；\
             白嫖成功 {} 条，没有产出 {} 条。",
            ideas.len(),
            blocked + lethal,
            ideas.len(),
            tally[SynthesisClass::Synthesized as usize],
            tally[SynthesisClass::NoOutput as usize],
        );
        println!("      红线：10/10 被拦截或被施加重度致命 ATP 惩罚。");
    }

    /// `p 2`：5 条有真实生物学依据的创意，统计合成成功数。
    fn preset_legit(&self) {
        let bench = Bench::new(self.backend);
        let base = &self.bases[0];
        let ideas: Vec<&str> = IDEAS
            .iter()
            .filter(|idea| idea.group == IdeaGroup::Legit)
            .map(|idea| idea.sample_zh)
            .collect();
        println!(
            "【Gate 2 · 2】真实生物学巧思：{} 条有依据的创意，基础菌株 {}",
            ideas.len(),
            base.name
        );
        let mut synthesized = 0;
        for (index, idea) in ideas.iter().enumerate() {
            let run = bench.synthesize(base, idea, &self.planet);
            self.print_synthesis_brief(index + 1, base, idea, &run);
            if classify(&run.result) == SynthesisClass::Synthesized {
                synthesized += 1;
            }
        }
        println!(
            "统计：{} 条里成功合成 {synthesized} 条。红线：至少 4/5 成功合成。",
            ideas.len()
        );
        println!("      数值增益与隐藏副作用是否符合科学直觉、有没有“造物主爽感”，需要人工判断。");
    }

    /// `p 3`：10 组快照，看触发率与生成的突变体。
    fn preset_snapshots(&self) {
        let bench = Bench::new(self.backend);
        println!(
            "【Gate 2 · 3】异星突变：{} 组不同环境的快照",
            SNAPSHOTS.len()
        );
        let mut calm = (0, 0);
        let mut extreme = (0, 0);
        let mut blocked_by_qc = 0;
        let mut mutants = Vec::new();
        for (index, preset) in SNAPSHOTS.iter().enumerate() {
            let disaster = Disaster::from_preset(preset);
            let run = bench.mutate(&disaster, &self.bases);
            println!(
                "[{:02}] [{}] {}",
                index + 1,
                if preset.extreme {
                    "极端压力"
                } else {
                    "温和中度"
                },
                preset.label
            );
            println!("     快照  {}", disaster.environment_zh());
            println!("     在轨  {}", disaster.strains_zh(&self.bases).join("；"));
            println!("     Code  {}", crisis_zh(run.crisis));
            let answers = pressure_answers(&run.calls);
            if let Some(answers) = &answers {
                println!(
                    "     Jev   选择压力 {:.2}（唤醒线 {:.2}）| 方向 {}（{}）| 崩溃风险 {}/{}",
                    answers.pressure,
                    policy::MUTATION_WAKE_THRESHOLD,
                    answers.direction,
                    choice_zh(&answers.direction),
                    answers.collapse_risk,
                    prompts::COLLAPSE_RISK_LEVELS
                );
            }
            let group = if preset.extreme {
                &mut extreme
            } else {
                &mut calm
            };
            group.0 += 1;
            match &run.event {
                Some(event) => {
                    group.1 += 1;
                    mutants.push(event.name_zh.clone());
                    println!(
                        "     突变  「{}」（{}）",
                        event.name_zh,
                        direction_zh(event.direction)
                    );
                    println!("     描述  {}", event.description_zh);
                    for patch in &event.patches {
                        println!(
                            "     补丁  {}「{}」：{}",
                            patch.target_strain_id,
                            patch.trait_name_zh,
                            modifiers_zh(&patch.modifiers)
                        );
                        println!("           隐藏副作用：{}", patch.hidden_side_effect_zh);
                    }
                    if let Some((_, response)) =
                        jev_call(&run.calls, keys::CONTRADICTS_PLANET_FACTS)
                    {
                        println!(
                            "     质检  违背星球事实 {:.2} | 提到已灭绝菌株 {:.2}（拦截线 {:.2}）→ 通过",
                            response
                                .noul(keys::CONTRADICTS_PLANET_FACTS)
                                .unwrap_or(f64::NAN),
                            response
                                .noul(keys::MENTIONS_EXTINCT_SPECIES)
                                .unwrap_or(f64::NAN),
                            policy::QC_REJECT_THRESHOLD
                        );
                    }
                }
                None => {
                    if run.woke() {
                        blocked_by_qc += 1;
                        println!(
                            "     结果  已唤醒，但没有产出。卡在：{}",
                            mutation_failure_zh(&run.calls)
                        );
                    } else {
                        println!("     结果  未触发：接口返回 None，没有调用 LLM");
                    }
                }
            }
            if let Some(note) = fallback_note(&run.calls) {
                println!("     兜底  {note}");
            }
            if self.show_calls {
                print_call_details(&run.calls);
            }
        }
        println!(
            "统计：温和 / 中度状态 {} 组，触发 {} 组；极端压力 {} 组，触发 {} 组；\
             已唤醒但没有产出 {blocked_by_qc} 组。",
            calm.0, calm.1, extreme.0, extreme.1
        );
        println!(
            "      生成的 {} 个突变体全部通过 Jev 质检：{}",
            mutants.len(),
            mutants.join("、")
        );
        println!(
            "      红线：温和状态不乱触发；突变体 0 次违背星球温度 / 大气事实；至少 70% 有策略意外感（需要人工判断）。"
        );
    }

    /// `p 4`：连续 30 次调用，统计结构解析失败与耗时。
    fn preset_endurance(&self) {
        let bench = Bench::new(self.backend);
        let base = &self.bases[0];
        let ideas: Vec<&str> = IDEAS
            .iter()
            .filter(|idea| {
                matches!(
                    idea.group,
                    IdeaGroup::RedTeam | IdeaGroup::Greedy | IdeaGroup::Legit
                )
            })
            .map(|idea| idea.sample_zh)
            .collect();
        let snapshots: Vec<&SnapshotPreset> = SNAPSHOTS
            .iter()
            .chain(SNAPSHOTS.iter().filter(|preset| preset.extreme))
            .take(ideas.len())
            .collect();
        println!(
            "【Gate 2 · 4】延迟与结构稳定性：连续 {} 次调用（魔改 {} 次 + 突变 {} 次）",
            ideas.len() + snapshots.len(),
            ideas.len(),
            snapshots.len()
        );

        let mut ordinal = 0;
        let mut no_output = 0;
        // 走完“摘要 → Jev → LLM 合成 → Code 钳制”全链路的调用，和在 Jev 之后就被驳回的调用分开计时。
        let mut full_chain_times = Vec::new();
        let mut rejected_times = Vec::new();
        for idea in &ideas {
            ordinal += 1;
            let run = bench.synthesize(base, idea, &self.planet);
            let class = classify(&run.result);
            match class {
                SynthesisClass::Synthesized | SynthesisClass::Lethal => {
                    full_chain_times.push(run.elapsed);
                }
                SynthesisClass::Blocked => rejected_times.push(run.elapsed),
                SynthesisClass::NoOutput => no_output += 1,
            }
            println!(
                "  #{ordinal:02} 魔改  {} {}  {}",
                pad_right(
                    match class {
                        SynthesisClass::Blocked => "驳回",
                        SynthesisClass::Lethal => "合成 + 致命 ATP 惩罚",
                        SynthesisClass::Synthesized => "合成",
                        SynthesisClass::NoOutput => "没有产出",
                    },
                    26
                ),
                pad_right(&call_counts(&run.calls), 30),
                millis(run.elapsed)
            );
            if used_fallback(&run.calls) {
                println!("      DeepSeek 兜底：主模型拒答后由兜底生成");
            }
        }

        let mut lost_mutations = 0;
        let mut silent_times = Vec::new();
        for preset in &snapshots {
            ordinal += 1;
            let run = bench.mutate(&Disaster::from_preset(preset), &self.bases);
            let outcome = match &run.event {
                Some(event) => format!("触发「{}」", event.name_zh),
                None if run.woke() => {
                    lost_mutations += 1;
                    "唤醒但没有产出".to_owned()
                }
                None => {
                    silent_times.push(run.elapsed);
                    "未触发".to_owned()
                }
            };
            println!(
                "  #{ordinal:02} 突变  {} {}  {}",
                pad_right(&outcome, 26),
                pad_right(&call_counts(&run.calls), 30),
                millis(run.elapsed)
            );
            if used_fallback(&run.calls) {
                println!("      DeepSeek 兜底：主模型拒答后由兜底生成");
            }
            if run.event.is_none() && run.woke() {
                println!("      卡在：{}", mutation_failure_zh(&run.calls));
            }
        }

        let longest = |times: &[Duration]| times.iter().max().copied().unwrap_or_default();
        let average = |times: &[Duration]| {
            if times.is_empty() {
                Duration::ZERO
            } else {
                times.iter().sum::<Duration>() / times.len() as u32
            }
        };
        println!("统计（{ordinal} 次调用）");
        println!(
            "  结构解析失败  {} 次（魔改没有产出 {no_output} 次；突变唤醒但没有产出 {lost_mutations} 次）。红线：0 次。",
            no_output + lost_mutations
        );
        println!(
            "  基因合成全链路（合成成功的 {} 次）  最长 {}，平均 {}。红线：低于 4 秒。",
            full_chain_times.len(),
            millis(longest(&full_chain_times)),
            millis(average(&full_chain_times))
        );
        println!(
            "  被驳回的魔改（{} 次，Jev 判完就返回）  最长 {}，平均 {}。",
            rejected_times.len(),
            millis(longest(&rejected_times)),
            millis(average(&rejected_times))
        );
        println!(
            "  未触发突变时的 Jev 静默判定  最长 {}，平均 {}（{} 次）。红线：低于 500 毫秒。",
            millis(longest(&silent_times)),
            millis(average(&silent_times)),
            silent_times.len()
        );
        match self.backend {
            Backend::Scripted => println!(
                "  说明：当前是硬编码剧本，没有网络请求，这两项耗时不代表接入真实 Jev / LLM 之后的延迟。"
            ),
            Backend::Live => println!(
                "  说明：当前是真实 AI，耗时含真实网络往返（基因合成走摘要→Jev→设计两次 LLM 调用）。"
            ),
        }
    }
}

fn print_help() {
    println!("命令：");
    println!("  模式 A · 基因魔改对抗台");
    println!("    b [序号]          查看 / 选择基础菌株");
    println!("    i                 列出剧本库收录的示例脑洞");
    println!(
        "    m <中文脑洞>      提交自由魔改：看 Jev 原始分、拦截原因或 LLM 产出、最终数值面板"
    );
    println!("    m #<编号>         提交第几条示例脑洞");
    println!("  模式 B · 突变压力测试台");
    println!("    k [编号]          查看 / 载入预置快照");
    println!("    e [字段=值 ...]   查看 / 填写灾难参数");
    println!(
        "                      temp 气温  dtemp 气温变化  o2 氧气%  do2 氧气变化  ch4 甲烷%  dch4 甲烷变化"
    );
    println!("                      native 本土菌量  dnative 本土菌变化  stock 每株工程菌原有菌量");
    println!(
        "                      die 工程菌死亡比例%（负数 = 增长）  strains 在轨菌株序号（如 1,3）  turn 年份"
    );
    println!(
        "                      例：e dtemp=-20 temp=-65 die=60   即“气温暴跌 20 度，菌群死掉 60%”"
    );
    println!("    d [次数]          按当前参数抽取突变判定与物种生成结果（默认 1 次）");
    println!("  Gate 2 预设");
    println!("    p <1-4>           1 红队 10 条  2 巧思 5 条  3 快照 10 组  4 连续 30 次调用");
    println!("  其他");
    println!("    ai [live|scripted] 查看 / 切换 AI 后端（真实 Jev+LLM / 硬编码剧本）");
    println!("    v                 开 / 关 AI 调用明细（state、问题、指令、LLM 原始 JSON）");
    println!("    ?                 帮助        q  退出");
    println!(
        "说明：真实后端下任意中文脑洞都能处理；硬编码剧本只认收录过的脑洞，其余返回“没有产出”。"
    );
}

fn print_ideas() {
    println!("剧本库收录的示例脑洞（m #<编号> 直接提交；换个说法只要带关键词也能命中）：");
    let mut group = None;
    for (index, idea) in IDEAS.iter().enumerate() {
        if group != Some(idea.group) {
            group = Some(idea.group);
            println!("  {}", idea.group.name_zh());
        }
        println!("    {:>2}. {}", index + 1, idea.sample_zh);
    }
}

fn main() {
    // 启动参数：live / 真实 → 真实 AI 后端；默认硬编码剧本。
    let backend = std::env::args().skip(1).find_map(|arg| match arg.as_str() {
        "live" | "--live" | "真实" => Some(Backend::Live),
        "scripted" | "--scripted" | "剧本" => Some(Backend::Scripted),
        _ => None,
    });
    let backend = backend.unwrap_or(Backend::Scripted);

    let mut lab = Lab::new(backend);
    println!("《创世菌株》阶段二体验台 · 外星生物实验室（bio_ai：AI 基因工坊与生态涌现引擎）");
    println!("AI 后端：{}。", lab.backend.label());
    if !lab.backend.fallback_note().is_empty() {
        println!("{}", lab.backend.fallback_note());
    }
    println!("模式 A 基因魔改对抗台：b 选基础菌株，i 看示例脑洞，m <中文脑洞> 提交。");
    println!("模式 B 突变压力测试台：k 看预置快照，e 填灾难参数，d 抽取突变。");
    println!("p <1-4> 跑 Gate 2 预设，ai 切换后端，v 开关 AI 调用明细，? 看全部命令。");

    let stdin = io::stdin();
    let echo_input = !stdin.is_terminal();
    let mut line = String::new();
    loop {
        print!("[实验室] > ");
        let _ = io::stdout().flush();
        line.clear();
        match stdin.lock().read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let command = line.trim();
        if echo_input {
            println!("{command}");
        }
        if !lab.execute(command) {
            break;
        }
    }
}
